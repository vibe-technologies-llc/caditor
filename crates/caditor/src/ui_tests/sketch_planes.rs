use caditor_document::{
    BodyOperation, Combine, CombineOperation, Edit, Extrude, ExtrudeExtent, FeatureId, FeatureKind,
    FeatureState, Move, ProjectionSource, RegionChoice, SolidFeature, Split, SplitAlong,
    Transaction, TransactionBuilder, TurnCentre, edge_outline,
};
use caditor_expression::Expression;
use caditor_geometry::{Plane, Point2, Point3, Vector3};
use caditor_kernel::EdgeReference;
use caditor_sketch::{EntityId, Sketch};
use egui::{Id, Key, Modifiers};

use super::{
    CAMERA_SETTLE, Harness, attached_body, extruded_plate, offer, open_combo, plane_height,
    rectangle, run_from_palette,
};
use crate::{
    commands::Command,
    editing::EditingCommand,
    feature_tree::FOLLOWS_DELETED,
    model::Action,
    selection::{Pickable, PrincipalPlane},
    sketch_toolbar,
};

#[test]
fn an_empty_new_sketch_that_something_uses_is_kept_and_the_notice_says_why() {
    let mut harness = Harness::new();

    harness.select([Pickable::Plane(PrincipalPlane::Xz)]);
    harness.click("New sketch");

    let feature = harness.editing().expect("the new sketch is being edited");
    let mut transaction = harness.document().transaction("Extrude the empty sketch");

    transaction.add_feature(
        "Empty extrusion",
        FeatureKind::Solid(SolidFeature::Extrude(Extrude {
            sketch: feature,
            regions: RegionChoice::All,
            extent: ExtrudeExtent::one_side(Expression::parse_stored("2 mm").unwrap(), false),
            operation: BodyOperation::NewBody,
            start: None,
            other_bodies: Vec::new(),
            taper: None,
            wall: None,
            direction: None,
        })),
    );
    harness.perform(Action::Apply(transaction.finish()));

    let features = harness.document().features().len();

    harness.click("Finish sketch");

    assert_eq!(harness.editing(), None);
    assert_eq!(harness.document().features().len(), features);
    assert!(harness.document().feature(feature).is_some());
    assert!(harness.shows("Kept the empty Sketch 1: Empty extrusion uses it."));
}

#[test]
fn a_new_sketch_on_the_selected_plane_is_edited_until_finished() {
    let mut harness = Harness::new();

    harness.select([Pickable::Plane(PrincipalPlane::Xz)]);
    harness.click("New sketch");

    let feature = harness.editing().expect("the new sketch is being edited");
    let created = harness.document().feature(feature).unwrap();

    assert_eq!(created.name, "Sketch 1");
    assert_eq!(harness.sketch(feature).plane(), Plane::XZ);
    assert_eq!(harness.model.undo_label(), Some("Create Sketch 1"));
    assert!(harness.workspace.viewport.selection().is_empty());

    harness.settle();

    assert!(harness.shows(sketch_toolbar::FINISH_LABEL));
    assert!(harness.shows("Fully constrained"));

    harness.click("Finish sketch");

    assert_eq!(harness.editing(), None);
    assert!(!harness.shows(sketch_toolbar::FINISH_LABEL));
    assert_eq!(harness.document().features().len(), 2);
    assert!(harness.shows("Removed the empty Sketch 1; Redo brings it back."));

    harness.perform(Action::Redo);

    assert_eq!(harness.document().features().len(), 3);
    assert_eq!(harness.editing(), None);

    harness.click("New sketch");

    assert!(harness.workspace.editing.is_choosing_plane());
    assert!(harness.shows("Click a plane or a flat face to sketch on"));

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();
    harness.frame();

    assert!(!harness.workspace.editing.is_choosing_plane());
    assert!(!harness.shows("Click a plane or a flat face to sketch on"));

    harness.perform(Action::Editing(EditingCommand::NewSketch(Some(
        PrincipalPlane::Yz,
    ))));

    let second = harness.editing().unwrap();

    assert_eq!(harness.document().feature(second).unwrap().name, "Sketch 2");

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();

    assert_eq!(harness.editing(), None);
    assert!(harness.document().feature(second).is_none());
    assert_eq!(harness.document().features().len(), 3);
}

#[test]
fn a_new_sketch_s_plane_is_chosen_from_its_card_as_well_as_in_the_view() {
    let mut harness = Harness::new();

    harness.select([]);
    harness.click("New sketch");
    harness.frame();

    assert!(harness.workspace.editing.is_choosing_plane());
    assert!(harness.shows(crate::plane_selector::UNCHOSEN));

    harness.click(crate::new_sketch_panel::CANCEL);
    harness.frame();

    assert!(!harness.workspace.editing.is_choosing_plane());
    assert!(!harness.shows(crate::plane_selector::UNCHOSEN));

    harness.click("New sketch");
    harness.frame();
    open_combo(&mut harness, crate::new_sketch_panel::PLANE);
    harness.click_lowest("The XZ plane");
    harness.frame();

    let feature = harness.editing().expect("the chosen plane is sketched on");

    assert_eq!(harness.sketch(feature).plane(), Plane::XZ);
    assert_eq!(harness.model.undo_label(), Some("Create Sketch 1"));
    assert!(!harness.workspace.editing.is_choosing_plane());
}

#[test]
fn undoing_the_creation_of_the_edited_sketch_ends_editing() {
    let mut harness = Harness::new();

    harness.select([Pickable::Plane(PrincipalPlane::Xy)]);
    harness.click("New sketch");

    assert!(harness.editing().is_some());

    harness.key(Key::Z, Modifiers::COMMAND);
    harness.frame();
    harness.frame();

    assert_eq!(harness.editing(), None);
    assert_eq!(harness.document().features().len(), 2);
    assert!(!harness.shows("Finish sketch"));
}

#[test]
fn a_sketch_started_on_a_selected_face_follows_it_when_the_body_changes() {
    let mut harness = Harness::new();

    let (extrude, top) = extruded_plate(&mut harness);

    harness.select([top]);
    harness.hover("New sketch");

    assert!(harness.shows_containing(
        "Start a sketch on the selected face; it follows the face when the model changes"
    ));

    harness.click("New sketch");
    harness.settle();

    let sketch = harness.editing().expect("the new sketch is edited");

    assert_eq!(harness.model.undo_label(), Some("Create Sketch 1"));
    assert_eq!(attached_body(&harness, sketch), Some(extrude));
    assert_eq!(plane_height(&harness, sketch), 10.0);
    assert!(harness.shows("Lies on Extrude 1 end face"));

    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.frame();
    harness.use_tool(Key::R);
    harness.click_at(Point2::new(10.0, 10.0));
    harness.click_at(Point2::new(20.0, 30.0));
    harness.settle();
    harness.click("Extrude");
    harness.settle();

    let boss = harness
        .workspace
        .editing
        .solid()
        .expect("the second extrusion is open");

    assert_eq!(
        harness.solid(boss).operation(),
        BodyOperation::Remove(extrude)
    );
    assert!((harness.body_volume(extrude) - (16000.0 - 2000.0)).abs() < 1.0);

    harness.perform(Action::Editing(EditingCommand::OpenSolid(extrude)));
    harness.type_into_field(Id::unique(("solid-field", "distance", extrude)), "25 mm");
    harness.settle();

    assert_eq!(plane_height(&harness, sketch), 25.0);
    assert!((harness.body_volume(extrude) - (40000.0 - 2000.0)).abs() < 1.0);
    assert_eq!(harness.model.evaluation().failed_count(), 0);
}

#[test]
fn a_sketch_started_on_the_face_of_a_turned_body_lines_up_with_the_world_axes() {
    let mut harness = Harness::new();

    let turned = Plane::with_x_axis(Point3::ZERO, Vector3::Z, Vector3::new(1.0, 1.0, 0.0)).unwrap();
    let mut outline = Sketch::new(turned);

    rectangle(
        &mut outline,
        Point2::new(-20.0, -20.0),
        Point2::new(20.0, 20.0),
    );
    harness.add_sketch(outline);
    harness.select([]);
    harness.click_tool("Extrude");
    harness.settle();
    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();
    harness.frame();

    let top = harness
        .built()
        .picks
        .pickables()
        .find(|pickable| {
            pickable.describe(harness.document(), harness.model.evaluation())
                == "Extrude 1 › Extrude 1 end face"
        })
        .expect("the top face is pickable");

    harness.select([top]);
    harness.click("New sketch");
    harness.settle();

    let sketch = harness.editing().expect("the new sketch is edited");
    let plane = harness.shown(sketch).plane();

    assert!((plane.x_axis() - Vector3::X).length() < 1e-9);
    assert!((plane.y_axis() - Vector3::Y).length() < 1e-9);
    assert_eq!(plane_height(&harness, sketch), 10.0);
    assert_eq!(harness.model.evaluation().failed_count(), 0);
}

#[test]
fn clicking_a_flat_face_while_choosing_a_plane_starts_a_sketch_on_it() {
    let mut harness = Harness::new();

    let (extrude, top) = extruded_plate(&mut harness);

    harness.select([]);
    harness.click("New sketch");

    assert!(harness.workspace.editing.is_choosing_plane());
    assert!(harness.shows("Click a plane or a flat face to sketch on"));

    harness.click_pickable(Plane::XY, Point2::new(20.0, 20.0), top);
    harness.settle();

    let sketch = harness.editing().expect("the new sketch is edited");

    assert!(!harness.workspace.editing.is_choosing_plane());
    assert_eq!(attached_body(&harness, sketch), Some(extrude));
    assert_eq!(plane_height(&harness, sketch), 10.0);
}

#[test]
fn the_tree_places_a_sketch_on_the_selected_face_and_detaches_it() {
    let mut harness = Harness::new();

    let (extrude, top) = extruded_plate(&mut harness);
    let mut transaction = harness.document().transaction("Add sketch");
    let mut loose = Sketch::new(Plane::XY);

    rectangle(&mut loose, Point2::new(5.0, 5.0), Point2::new(15.0, 15.0));

    let sketch = transaction.add_feature("Loose", FeatureKind::from(loose));

    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();

    harness.select([top]);
    harness.click_button("Show details of Loose");
    harness.click("Place on selected face");
    harness.settle();

    assert_eq!(harness.model.undo_label(), Some("Place Loose on a face"));
    assert_eq!(attached_body(&harness, sketch), Some(extrude));
    assert_eq!(plane_height(&harness, sketch), 10.0);
    assert!(harness.shows("Lies on Extrude 1 end face"));

    harness.click("Detach");
    harness.settle();

    assert_eq!(
        harness.model.undo_label(),
        Some("Detach Loose from its face")
    );
    assert_eq!(attached_body(&harness, sketch), None);
    assert_eq!(harness.sketch(sketch).plane().origin().z, 10.0);
    assert!(!harness.shows("Lies on Extrude 1 end face"));

    harness.perform(Action::Undo);
    harness.perform(Action::Undo);
    harness.settle();

    assert_eq!(attached_body(&harness, sketch), None);
    assert_eq!(plane_height(&harness, sketch), 0.0);
}

#[test]
fn a_sketch_is_placed_on_the_selected_face_and_detached_from_the_palette() {
    let mut harness = Harness::new();

    let (extrude, top) = extruded_plate(&mut harness);
    let mut transaction = harness.document().transaction("Add sketch");
    let mut loose = Sketch::new(Plane::XY);

    rectangle(&mut loose, Point2::new(5.0, 5.0), Point2::new(15.0, 15.0));

    let sketch = transaction.add_feature("Loose", FeatureKind::from(loose));

    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();

    harness.click("Loose");

    assert_eq!(
        offer(&harness, Command::PlaceSketch).availability,
        Err("Select a datum plane or a flat face to place the sketch on".into())
    );
    assert_eq!(
        offer(&harness, Command::DetachSketch).availability,
        Err(
            "Loose does not lie on a face or datum plane, and nothing it follows was deleted"
                .into()
        )
    );

    harness.select([top]);
    run_from_palette(&mut harness, "place sketch");
    harness.settle();

    assert_eq!(harness.model.undo_label(), Some("Place Loose on a face"));
    assert_eq!(attached_body(&harness, sketch), Some(extrude));
    assert_eq!(plane_height(&harness, sketch), 10.0);

    run_from_palette(&mut harness, "detach sketch");
    harness.settle();

    assert_eq!(
        harness.model.undo_label(),
        Some("Detach Loose from its face")
    );
    assert_eq!(attached_body(&harness, sketch), None);
    assert_eq!(harness.sketch(sketch).plane().origin().z, 10.0);
}

#[test]
fn leaving_a_sketch_for_a_feature_built_on_it_is_quiet_and_starting_another_says_what_closed() {
    let mut harness = Harness::new();

    let sketch = harness.draw_on_new_sketch();

    harness.use_tool(Key::R);
    harness.click_at(Point2::new(10.0, 10.0));
    harness.click_at(Point2::new(40.0, 30.0));
    harness.settle();

    harness.click("Extrude");
    harness.settle();

    let announced = |harness: &Harness| {
        harness
            .model
            .notice()
            .is_some_and(|notice| notice.text.starts_with("Finished"))
    };

    assert!(harness.workspace.editing.solid().is_some());
    assert!(!announced(&harness));

    harness.perform(Action::Editing(EditingCommand::Enter(sketch)));
    harness.perform(Action::Editing(EditingCommand::NewSketch(None)));

    assert!(harness.workspace.editing.is_choosing_plane());
    assert_eq!(
        harness.model.notice().map(|notice| notice.text.as_str()),
        Some("Finished Sketch 1 to start a new sketch.")
    );
}

fn extruded_outline(
    transaction: &mut TransactionBuilder<'_>,
    name: &str,
    outline: Sketch,
    height: &str,
) -> FeatureId {
    let sketch = transaction.add_feature(format!("{name} outline"), FeatureKind::from(outline));
    transaction.add_feature(
        name,
        FeatureKind::Solid(SolidFeature::Extrude(Extrude {
            sketch,
            regions: RegionChoice::All,
            extent: ExtrudeExtent::one_side(Expression::parse_stored(height).unwrap(), false),
            operation: BodyOperation::NewBody,
            start: None,
            other_bodies: Vec::new(),
            taper: None,
            wall: None,
            direction: None,
        })),
    )
}

fn moved_along_x(body: FeatureId, distance: &str) -> FeatureKind {
    let zero = |unit: &str| Expression::parse_stored(&format!("0 {unit}")).unwrap();

    FeatureKind::Move(Move {
        body,
        more_bodies: Vec::new(),
        offset: [
            Expression::parse_stored(distance).unwrap(),
            zero("mm"),
            zero("mm"),
        ],
        turn: [zero("deg"), zero("deg"), zero("deg")],
        copy: false,
        about: TurnCentre::Origin,
        frame: None,
    })
}

struct SplitRing {
    ring: FeatureId,
    half: FeatureId,
    moved: FeatureId,
}

fn split_and_moved_ring(harness: &mut Harness) -> SplitRing {
    let mut ring = Sketch::new(Plane::XY);
    let mut tool = Sketch::new(Plane::XY);

    ring.add_circle(Point2::ZERO, 10.0);
    ring.add_circle(Point2::ZERO, 6.0);
    rectangle(&mut tool, Point2::new(0.0, -15.0), Point2::new(20.0, 15.0));

    let mut transaction = harness.document().transaction("Build");

    let ring = extruded_outline(&mut transaction, "Ring", ring, "4 mm");
    let tool = extruded_outline(&mut transaction, "Tool", tool, "6 mm");

    let half = transaction.add_feature(
        "Split 1",
        FeatureKind::Split(Split {
            body: ring,
            along: SplitAlong::Body(tool),
            flipped: false,
        }),
    );
    let moved = transaction.add_feature("Move 1", moved_along_x(half, "5 mm"));

    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();
    harness.frame();
    harness.frame();
    SplitRing { ring, half, moved }
}

fn face_of(harness: &mut Harness, body: FeatureId, ending: &str) -> Pickable {
    let pickables: Vec<Pickable> = harness.built().picks.pickables().collect();

    pickables
        .into_iter()
        .find(|pickable| {
            matches!(pickable, Pickable::Face { body: on, .. } if *on == body)
                && pickable
                    .describe(harness.document(), harness.model.evaluation())
                    .ends_with(ending)
        })
        .unwrap_or_else(|| panic!("a face of the body ending with {ending:?} is pickable"))
}

#[test]
fn a_sketch_on_a_cut_face_of_a_split_and_moved_ring_attaches_and_follows_the_move() {
    let mut harness = Harness::new();

    let SplitRing { half, moved, .. } = split_and_moved_ring(&mut harness);
    let cut = face_of(&mut harness, half, "part 1 of 2");

    assert_eq!(harness.model.evaluation().failed_count(), 0);

    harness.select([cut]);
    harness.click("New sketch");
    harness.settle();

    let sketch = harness.editing().expect("the new sketch is edited");
    let plane = harness.shown(sketch).plane();

    assert_eq!(harness.model.undo_label(), Some("Create Sketch 1"));
    assert_eq!(attached_body(&harness, sketch), Some(half));
    assert!((plane.origin().x - 5.0).abs() < 1e-9);
    assert!((plane.normal() + Vector3::X).length() < 1e-9);
    assert_eq!(harness.model.evaluation().failed_count(), 0);

    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.frame();
    harness.use_tool(Key::R);
    harness.click_at(Point2::new(7.0, 1.0));
    harness.click_at(Point2::new(9.0, 3.0));
    harness.click("Finish sketch");
    harness.perform(Action::Apply(Transaction::single(
        "Move further",
        Edit::SetFeatureKind {
            id: moved,
            kind: moved_along_x(half, "8 mm"),
        },
    )));
    harness.settle();

    assert!((harness.shown(sketch).plane().origin().x - 8.0).abs() < 1e-9);
    assert_eq!(harness.model.evaluation().failed_count(), 0);
}

#[test]
fn a_cut_face_whose_pieces_lie_in_different_places_is_refused_saying_so() {
    let mut harness = Harness::new();

    let SplitRing { ring, half, .. } = split_and_moved_ring(&mut harness);
    let mut transaction = harness.document().transaction("Join");

    transaction.add_feature(
        "Combine 1",
        FeatureKind::Combine(Combine::new(ring, half, CombineOperation::Join)),
    );
    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();
    harness.frame();
    harness.frame();

    let cut = face_of(&mut harness, ring, "part 1 of 4");
    let features = harness.document().features().len();

    assert_eq!(harness.model.evaluation().failed_count(), 0);

    harness.select([cut]);
    harness.click("New sketch");
    harness.settle();

    assert_eq!(harness.editing(), None);
    assert_eq!(harness.document().features().len(), features);
    assert_eq!(
        harness.model.notice().map(|notice| notice.text.as_str()),
        Some(
            "New sketch: The selected face is one of 4 pieces sharing its name in different \
             places, and nothing tells them apart; select another face or a plane."
        )
    );

    let top = face_of(&mut harness, ring, "Ring end face, part 1 of 2");

    harness.select([top]);
    harness.click("New sketch");
    harness.settle();

    let sketch = harness
        .editing()
        .expect("the sketch on the top in one plane is edited");

    assert_eq!(attached_body(&harness, sketch), Some(ring));
    assert_eq!(plane_height(&harness, sketch), 4.0);
    assert_eq!(harness.model.evaluation().failed_count(), 0);
}

#[test]
fn a_datum_on_a_corner_shared_by_the_pieces_of_a_cut_face_is_refused_saying_so() {
    let mut harness = Harness::new();

    let SplitRing { half, .. } = split_and_moved_ring(&mut harness);
    let corner = harness
        .built()
        .picks
        .pickables()
        .find(|pickable| matches!(pickable, Pickable::Vertex { body, .. } if *body == half))
        .expect("a corner of the half is pickable");

    harness.select([corner]);

    let end = harness.document().features().len();
    let refusal = crate::datum_tools::point_from_selection(
        &harness.model,
        harness.workspace.viewport.selection(),
        end,
    )
    .expect_err("a corner the pieces share cannot place a point");

    assert_eq!(
        refusal.to_string(),
        "The selected corner is one of 2 corners between the same faces here, and nothing tells \
         them apart; select another corner"
    );
}

fn projected_top_front_edge(harness: &mut Harness, body: FeatureId, sketch: FeatureId) -> EntityId {
    let plane = harness.shown(sketch).plane();
    let solid = harness.model.evaluation().body(body).unwrap();
    let (edge, _) = solid
        .edges()
        .find(|(_, edge)| {
            let middle = edge.curve().point(edge.interval().middle());
            middle.distance(Point3::new(20.0, 0.0, 10.0)) < 1e-9
        })
        .unwrap();

    let reference = EdgeReference::capture(solid, edge).unwrap();
    let outline = edge_outline(solid, edge, &plane).unwrap();
    let mut transaction = harness.document().transaction("Project");

    let projected = transaction.add_projection(
        sketch,
        ProjectionSource::Edge {
            body,
            edge: reference,
        },
        &outline,
    );

    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();
    projected
}

fn line_in_world(harness: &Harness, sketch: FeatureId, line: EntityId) -> [Point3; 2] {
    let shown = harness.shown(sketch);
    let (start, end) = shown.line_endpoints(line).unwrap();

    [start, end].map(|point| shown.plane().to_world(point))
}

#[test]
fn detaching_a_sketch_whose_body_was_deleted_keeps_its_projected_edges_where_they_were() {
    let mut harness = Harness::new();

    let (extrude, top) = extruded_plate(&mut harness);
    let mut transaction = harness.document().transaction("Add sketch");
    let mut loose = Sketch::new(Plane::XY);

    rectangle(&mut loose, Point2::new(5.0, 5.0), Point2::new(15.0, 15.0));

    let sketch = transaction.add_feature("Loose", FeatureKind::from(loose));

    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();
    harness.select([top]);
    harness.click_button("Show details of Loose");
    harness.click("Place on selected face");
    harness.settle();

    let projected = projected_top_front_edge(&mut harness, extrude, sketch);
    let before = line_in_world(&harness, sketch, projected);
    let deletion = harness.document().deletion(&[extrude], "Delete Extrude 1");

    harness.perform(Action::Apply(deletion));
    harness.settle();

    let failed = matches!(
        harness.model.evaluation().feature(sketch).unwrap().state,
        FeatureState::Failed(_)
    );
    let advised = harness.shows("Detach the sketch to keep it where it is, or undo the deletion.");

    harness.click("Detach");
    harness.settle();

    let definition = harness.document().feature(sketch).unwrap().kind.clone();
    let FeatureKind::Sketch(detached) = definition else {
        panic!("Loose is a sketch");
    };
    let after = line_in_world(&harness, sketch, projected);

    assert!(failed);
    assert!(advised);
    assert_eq!(
        harness.model.undo_label(),
        Some("Detach Loose from its face")
    );
    assert_eq!(
        harness.model.evaluation().feature(sketch).unwrap().state,
        FeatureState::UpToDate
    );
    assert!(detached.attachment.is_none());
    assert!(detached.projection(projected).is_none());
    assert!(
        before
            .iter()
            .zip(&after)
            .all(|(was, is)| was.distance(*is) < 1e-9)
    );
}

#[test]
fn a_sketch_projecting_a_deleted_body_offers_to_detach_from_it_and_keeps_its_curves() {
    let mut harness = Harness::new();

    let (extrude, _) = extruded_plate(&mut harness);
    let mut transaction = harness.document().transaction("Add sketch");

    let lid = transaction.add_feature(
        "Lid",
        FeatureKind::from(Sketch::new(
            Plane::new(Point3::new(0.0, 0.0, 10.0), Vector3::Z).unwrap(),
        )),
    );

    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();

    let projected = projected_top_front_edge(&mut harness, extrude, lid);
    let before = line_in_world(&harness, lid, projected);
    let deletion = harness.document().deletion(&[extrude], "Delete Extrude 1");

    harness.perform(Action::Apply(deletion));
    harness.settle();
    harness.click_button("Show details of Lid");
    harness.settle();

    let offered = harness.shows(FOLLOWS_DELETED);
    let advised = harness.shows("Detach the sketch to keep it where it is, or undo the deletion.");

    harness.click("Detach");
    harness.settle();

    let after = line_in_world(&harness, lid, projected);

    assert!(offered);
    assert!(advised);
    assert_eq!(
        harness.model.undo_label(),
        Some("Detach Lid from what was deleted")
    );
    assert_eq!(
        harness.model.evaluation().feature(lid).unwrap().state,
        FeatureState::UpToDate
    );
    assert!(!harness.shows(FOLLOWS_DELETED));
    assert!(
        before
            .iter()
            .zip(&after)
            .all(|(was, is)| was.distance(*is) < 1e-9)
    );
}
