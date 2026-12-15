use std::f64::consts::PI;

use caditor_document::{
    BodyOperation, Draft, Extrude, ExtrudeExtent, FeatureId, FeatureKind, PlaneReference,
    RegionChoice, SolidFeature,
};
use caditor_expression::Expression;
use caditor_geometry::{Plane, Point2};
use caditor_kernel::Surface;
use caditor_sketch::Sketch;
use egui::{Event, Id, Key, Modifiers};

use super::{
    CAMERA_SETTLE, Harness, Wheel, drag_value_arrow, extruded_plate, length_value,
    run_from_palette, volume_about,
};
use crate::{
    bodies, draft_panel, model::Action, move_manipulator::Handle, reference_picking::Slot,
    selection::Pickable, value_gauges::Measured,
};

const SIDE: f64 = 40.0;
const HEIGHT: f64 = 10.0;

fn draft_of(harness: &Harness, feature: FeatureId) -> &Draft {
    harness
        .document()
        .feature(feature)
        .and_then(|feature| feature.kind.draft())
        .unwrap()
}

fn walls(harness: &mut Harness) -> Vec<Pickable> {
    let faces: Vec<Pickable> = harness
        .built()
        .picks
        .pickables()
        .filter(|pickable| matches!(pickable, Pickable::Face { .. }))
        .collect();
    faces
        .into_iter()
        .filter(|pickable| {
            let Pickable::Face { body, face } = *pickable else {
                return false;
            };
            let Some(result) = harness
                .model
                .evaluation()
                .body_result(body)
                .and_then(|result| result.solid())
            else {
                return false;
            };
            bodies::find_face(result, face)
                .and_then(|found| result.solid.face(found))
                .is_some_and(|face| match face.surface() {
                    Surface::Plane(plane) => plane.frame().normal().z.abs() < 0.5,
                    _ => false,
                })
        })
        .collect()
}

fn slope(degrees: f64) -> f64 {
    degrees.to_radians().tan()
}

fn drafted(sides: [f64; 4]) -> f64 {
    let [east, west, north, south] = sides.map(slope);

    let area = |z: f64| (SIDE - (east + west) * z) * (SIDE - (north + south) * z);
    HEIGHT / 6.0 * (area(0.0) + 4.0 * area(HEIGHT / 2.0) + area(HEIGHT))
}

fn close_feature(harness: &mut Harness) {
    for _ in 0..2 {
        harness.key(Key::Escape, Modifiers::NONE);
        harness.frame();
        harness.frame();
    }
}

#[test]
fn the_palette_drafts_selected_walls_from_their_floor_and_a_clicked_wall_takes_its_own_angle() {
    let mut harness = Harness::new();

    let (plate, _) = extruded_plate(&mut harness);
    let sides = walls(&mut harness);
    let Some(Pickable::Face { face: first, .. }) = sides.first().copied() else {
        panic!("the plate has walls");
    };

    assert_eq!(sides.len(), 4);

    harness.select(sides);
    run_from_palette(&mut harness, "Draft");
    harness.settle();

    let draft = harness
        .workspace
        .editing
        .solid()
        .expect("the draft is open");

    assert_eq!(harness.model.undo_label(), Some("Create Draft 1"));
    assert_eq!(draft_of(&harness, draft).faces.len(), 4);
    assert!(matches!(
        draft_of(&harness, draft).neutral,
        PlaneReference::Face(_)
    ));
    assert_eq!(harness.model.evaluation().failed_count(), 0);
    assert!(volume_about(&harness, plate, drafted([3.0; 4])));
    assert!(harness.shows("Faces to draft"));
    assert!(harness.shows("Click faces to draft them, and again to leave one out"));
    assert!(harness.shows_containing("Toward +Z"));

    harness.type_into_field(Id::unique(("draft-angle", "Draft angle", draft)), "5 deg");
    harness.settle();

    assert!(volume_about(&harness, plate, drafted([5.0; 4])));

    harness.click("Choose faces");
    harness.frame();

    assert_eq!(
        harness
            .workspace
            .editing
            .picking()
            .map(|picking| picking.slot),
        Some(Slot::DraftOwnAngle)
    );

    harness.click_pickable(
        Plane::XY,
        Point2::new(20.0, 20.0),
        Pickable::ShellFace {
            feature: draft,
            face: first,
        },
    );
    harness.settle();

    assert_eq!(draft_of(&harness, draft).own.len(), 1);
    assert_eq!(draft_of(&harness, draft).faces.len(), 3);
    assert_eq!(
        harness.model.undo_label(),
        Some("Give a face of Draft 1 its own draft angle")
    );

    harness.type_into_field(Id::unique(("draft-own-angle", draft, 0_usize)), "10 deg");
    harness.settle();

    assert_eq!(harness.model.evaluation().failed_count(), 0);
    assert!(volume_about(
        &harness,
        plate,
        drafted([10.0, 5.0, 5.0, 5.0])
    ));

    close_feature(&mut harness);

    for _ in 0..4 {
        harness.key(Key::Z, Modifiers::COMMAND);
        harness.frame();
    }

    harness.settle();

    assert!(volume_about(&harness, plate, SIDE * SIDE * HEIGHT));
}

#[test]
fn flipping_the_pull_widens_the_walls_and_the_split_adds_an_angle_beyond() {
    let mut harness = Harness::new();

    let (plate, _) = extruded_plate(&mut harness);
    let sides = walls(&mut harness);

    harness.select(sides);
    run_from_palette(&mut harness, "Draft");
    harness.settle();

    let draft = harness
        .workspace
        .editing
        .solid()
        .expect("the draft is open");
    let flipped = draft_of(&harness, draft).flipped;

    harness.hold_still();
    harness.click(draft_panel::FLIP);
    harness.settle();

    assert_eq!(harness.model.undo_label(), Some("Edit Draft 1"));
    assert_ne!(draft_of(&harness, draft).flipped, flipped);
    assert!(harness.shows_containing("Toward -Z"));
    assert!(volume_about(&harness, plate, drafted([-3.0; 4])));

    let panel = harness.position_of("Pull direction");

    harness.wheel_until_shown(panel, draft_panel::SPLIT, Wheel::Down);
    harness.hold_still();
    harness.click(draft_panel::SPLIT);
    harness.settle();

    assert!(draft_of(&harness, draft).beyond.is_some());

    let panel = harness.position_of(draft_panel::SPLIT);

    harness.wheel_until_shown(panel, "Angle beyond", Wheel::Down);

    assert!(harness.shows("Angle beyond"));
    assert_eq!(harness.model.evaluation().failed_count(), 0);
    assert_eq!(harness.model.undo_label(), Some("Edit Draft 1"));
}

#[test]
fn dragging_the_draft_angle_arrow_changes_the_angle_in_one_undoable_change() {
    let mut harness = Harness::new();

    let (plate, _) = extruded_plate(&mut harness);
    let sides = walls(&mut harness);

    harness.select(sides);
    run_from_palette(&mut harness, "Draft");
    harness.settle();
    harness.select([]);

    let draft = harness
        .workspace
        .editing
        .solid()
        .expect("the draft is open");

    let step = drag_value_arrow(&mut harness, Measured::DraftAngle, 15.0);
    let angle = length_value(&harness, &draft_of(&harness, draft).angle);

    assert_eq!(harness.model.undo_label(), Some("Edit Draft 1"));
    assert!((angle - 18.0).abs() <= step, "{angle} with steps of {step}");
    assert_eq!(harness.model.evaluation().failed_count(), 0);
    assert!(volume_about(&harness, plate, drafted([angle; 4])));

    harness.key(Key::Z, Modifiers::COMMAND);
    harness.frame();
    harness.settle();

    assert!((length_value(&harness, &draft_of(&harness, draft).angle) - 3.0).abs() < 1e-9);
}

#[test]
fn an_angle_typed_over_the_draft_arrow_sets_the_draft_angle() {
    let mut harness = Harness::new();

    let (plate, _) = extruded_plate(&mut harness);
    let sides = walls(&mut harness);

    harness.select(sides);
    run_from_palette(&mut harness, "Draft");
    harness.settle();
    harness.select([]);

    let draft = harness
        .workspace
        .editing
        .solid()
        .expect("the draft is open");

    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.frame();

    let at = harness
        .workspace
        .viewport
        .handle_position(Handle::Value(Measured::DraftAngle), 0.0)
        .expect("the draft angle arrow is shown");

    harness.events.push(Event::PointerMoved(at));
    harness.frame();
    harness.frame();
    harness.type_text("6");
    harness.key(Key::Enter, Modifiers::NONE);
    harness.frame();
    harness.settle();

    assert_eq!(harness.model.undo_label(), Some("Edit Draft 1"));
    assert!((length_value(&harness, &draft_of(&harness, draft).angle) - 6.0).abs() < 1e-9);
    assert!(volume_about(&harness, plate, drafted([6.0; 4])));
}

const BOSS_RADIUS: f64 = 5.0;
const BOSS_HEIGHT: f64 = 6.0;

fn add_boss(harness: &mut Harness, plate: FeatureId) {
    let mut outline = Sketch::new(Plane::XY);

    outline.add_circle(Point2::new(20.0, 20.0), BOSS_RADIUS);

    let mut transaction = harness.document().transaction("Add a boss");

    let sketch = transaction.add_feature("Boss sketch", FeatureKind::from(outline));

    transaction.add_feature(
        "Boss",
        FeatureKind::Solid(SolidFeature::Extrude(Extrude {
            sketch,
            regions: RegionChoice::All,
            extent: ExtrudeExtent::one_side(
                Expression::parse_stored(&format!("{} mm", HEIGHT + BOSS_HEIGHT)).unwrap(),
                false,
            ),
            operation: BodyOperation::Add(plate),
            start: None,
            other_bodies: Vec::new(),
            taper: None,
            wall: None,
            direction: None,
        })),
    );
    harness.perform(Action::Apply(transaction.finish()));
    harness.settle();
}

fn round_faces(harness: &mut Harness) -> Vec<Pickable> {
    let faces: Vec<Pickable> = harness
        .built()
        .picks
        .pickables()
        .filter(|pickable| matches!(pickable, Pickable::Face { .. }))
        .collect();
    faces
        .into_iter()
        .filter(|pickable| {
            let Pickable::Face { body, face } = *pickable else {
                return false;
            };
            harness
                .model
                .evaluation()
                .body_result(body)
                .and_then(|result| result.solid())
                .and_then(|result| {
                    let found = bodies::find_face(result, face)?;
                    Some(result.solid.face(found)?.surface().clone())
                })
                .is_some_and(|surface| matches!(surface, Surface::Cylinder(_) | Surface::Cone(_)))
        })
        .collect()
}

fn with_drafted_boss(degrees: f64) -> f64 {
    let top = BOSS_RADIUS - BOSS_HEIGHT * slope(degrees);
    let boss = PI * BOSS_HEIGHT * (BOSS_RADIUS * BOSS_RADIUS + BOSS_RADIUS * top + top * top) / 3.0;
    SIDE * SIDE * HEIGHT + boss
}

#[test]
fn a_boss_drafted_from_the_palette_narrows_into_a_cone_from_the_plate() {
    let mut harness = Harness::new();

    let (plate, _) = extruded_plate(&mut harness);

    add_boss(&mut harness, plate);

    let side = round_faces(&mut harness);

    assert_eq!(side.len(), 1);
    assert!(volume_about(&harness, plate, with_drafted_boss(0.0)));

    harness.select(side);
    run_from_palette(&mut harness, "Draft");
    harness.settle();

    let draft = harness
        .workspace
        .editing
        .solid()
        .expect("the draft is open");

    assert_eq!(harness.model.undo_label(), Some("Create Draft 1"));
    assert!(matches!(
        draft_of(&harness, draft).neutral,
        PlaneReference::Face(_)
    ));
    assert_eq!(harness.model.evaluation().failed_count(), 0);
    assert!(volume_about(&harness, plate, with_drafted_boss(3.0)));
    assert!(harness.shows_containing("Toward +Z"));

    harness.type_into_field(Id::unique(("draft-angle", "Draft angle", draft)), "5 deg");
    harness.settle();
    harness.select([]);
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.frame();

    assert!(volume_about(&harness, plate, with_drafted_boss(5.0)));
    assert!(
        harness
            .workspace
            .viewport
            .handle_position(Handle::Value(Measured::DraftAngle), 0.0)
            .is_some(),
        "the draft angle arrow stands on the round face"
    );

    close_feature(&mut harness);

    for _ in 0..2 {
        harness.key(Key::Z, Modifiers::COMMAND);
        harness.frame();
    }

    harness.settle();

    assert!(volume_about(&harness, plate, with_drafted_boss(0.0)));
}

#[test]
fn draft_uses_a_preselected_neutral_plane_and_names_own_angle_only_state() {
    let mut harness = Harness::new();

    let (_, _) = extruded_plate(&mut harness);
    let sides = walls(&mut harness);
    let first_wall = *sides.first().expect("a wall face");

    harness.select([
        first_wall,
        Pickable::Plane(crate::selection::PrincipalPlane::Xy),
    ]);
    run_from_palette(&mut harness, "Draft");
    harness.settle();

    let draft = harness
        .workspace
        .editing
        .solid()
        .expect("the draft is open");

    assert_eq!(
        draft_of(&harness, draft).neutral,
        PlaneReference::Principal(caditor_document::PrincipalPlane::Xy)
    );

    harness.click(draft_panel::ADD_OWN_ANGLE);
    harness.frame();

    let Pickable::Face { face, .. } = first_wall else {
        panic!("a wall face");
    };

    harness.click_pickable(
        Plane::XY,
        Point2::new(20.0, 0.0),
        Pickable::ShellFace {
            feature: draft,
            face,
        },
    );
    harness.settle();

    assert!(draft_of(&harness, draft).faces.is_empty());
    assert_eq!(draft_of(&harness, draft).own.len(), 1);
    assert!(harness.shows("None: every drafted face takes its own angle"));

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.frame();

    let step = drag_value_arrow(&mut harness, Measured::DraftFaceAngle(0), 10.0);
    let own_angle = length_value(&harness, &draft_of(&harness, draft).own[0].angle);

    assert!(
        (own_angle - 13.0).abs() <= step,
        "expected ~13 deg, got {own_angle} with step {step}"
    );
}
