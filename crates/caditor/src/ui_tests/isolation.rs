use caditor_document::FeatureId;
use caditor_geometry::{Plane, Point2};
use caditor_sketch::Sketch;
use egui::accesskit::Role;

use super::{Harness, add_block, edit_free_sketch, pickable_described, run_from_palette};
use crate::{
    analysis::Band,
    blend_tools::{self, BlendError},
    combine_tools, hole_tools, interference_panel, measure_panel, mirror_tools,
    model::Action,
    scene_palette::{Canvas, Contrast},
    selection::{Pickable, Selection},
    thread_tools, toolbar,
};

struct Blocks {
    plate: FeatureId,
    peg: FeatureId,
    plate_top: Pickable,
    peg_bottom: Pickable,
}

fn overlapping_blocks(harness: &mut Harness) -> Blocks {
    let plate = add_block(
        harness,
        "Plate",
        [Point2::new(0.0, 0.0), Point2::new(20.0, 10.0)],
        "10 mm",
    );
    let peg = add_block(
        harness,
        "Peg",
        [Point2::new(10.0, 0.0), Point2::new(30.0, 10.0)],
        "5 mm",
    );

    harness.select([]);

    let plate_top = pickable_described(harness, "Plate › Plate end face");
    let peg_bottom = pickable_described(harness, "Peg › Peg start face");

    Blocks {
        plate,
        peg,
        plate_top,
        peg_bottom,
    }
}

fn isolate(harness: &mut Harness, body: FeatureId) {
    harness.perform(Action::Isolate(vec![body]));
    harness.frame();
    harness.frame();
}

fn selected_of(harness: &Harness, body: FeatureId) -> usize {
    harness
        .workspace
        .viewport
        .selection()
        .iter()
        .filter(|pickable| pickable.body() == Some(body))
        .count()
}

fn spoken_items(harness: &Harness) -> Vec<String> {
    harness
        .accessible
        .iter()
        .filter(|(_, node)| node.role() == Role::ListItem)
        .filter_map(|(_, node)| node.label().or_else(|| node.value()))
        .map(str::to_owned)
        .collect()
}

fn blocked_faces(harness: &mut Harness, meshes: usize) -> usize {
    let blocked = Band::Blocked.colour(Contrast::Standard.palette(Canvas::Dark));

    harness
        .built_with_meshes(meshes)
        .scene
        .meshes
        .iter()
        .flat_map(|mesh| mesh.faces.iter())
        .filter(|face| face.color == blocked)
        .count()
}

#[test]
fn a_body_left_out_by_isolation_is_neither_described_nor_selected() {
    let mut harness = Harness::new();

    let blocks = overlapping_blocks(&mut harness);

    isolate(&mut harness, blocks.peg);
    harness.context.enable_accesskit();
    harness.frame();
    harness.frame();

    let description = harness.view_description().unwrap_or_default();
    let items = spoken_items(&harness);

    harness.context.disable_accesskit();
    harness.select([blocks.plate_top]);
    harness.frame();

    let kept_after_pruning = selected_of(&harness, blocks.plate);

    harness.select([blocks.peg_bottom]);
    run_from_palette(&mut harness, "Select all faces, edges or vertices");
    harness.frame();

    let all_of_plate = selected_of(&harness, blocks.plate);
    let all_of_peg = selected_of(&harness, blocks.peg);

    harness.select([blocks.peg_bottom]);
    run_from_palette(&mut harness, "Invert the selection");
    harness.frame();

    let inverse_of_plate = selected_of(&harness, blocks.plate);
    let inverse_of_peg = selected_of(&harness, blocks.peg);

    harness.select([blocks.peg_bottom]);
    run_from_palette(&mut harness, "Select faces or edges like the selected ones");
    harness.frame();

    let similar_of_plate = selected_of(&harness, blocks.plate);
    let similar_of_peg = selected_of(&harness, blocks.peg);

    harness.select([blocks.peg_bottom]);
    harness.click("Bodies (2)");
    harness.settle();
    harness.click_topmost_button("More actions for Plate");
    harness.frame();
    harness.click("Select the whole body");
    harness.settle();

    let whole_of_plate = selected_of(&harness, blocks.plate);

    assert!(
        description.starts_with("1 body shown: Peg"),
        "{description}"
    );
    assert!(description.contains("1 body hidden"), "{description}");
    assert!(!description.contains("Plate ("), "{description}");
    assert!(
        items.iter().any(|item| item.starts_with("Body Peg")),
        "{items:?}"
    );
    assert!(
        !items.iter().any(|item| item.starts_with("Body Plate")),
        "{items:?}"
    );
    assert_eq!(kept_after_pruning, 0);
    assert_eq!(all_of_plate, 0);
    assert_eq!(all_of_peg, 6);
    assert_eq!(inverse_of_plate, 0);
    assert_eq!(inverse_of_peg, 5);
    assert_eq!(similar_of_plate, 0);
    assert_eq!(similar_of_peg, 2);
    assert_eq!(whole_of_plate, 0);
}

#[test]
fn a_body_left_out_by_isolation_neither_blocks_reach_nor_interferes_nor_is_weighed() {
    let mut harness = Harness::new();

    let blocks = overlapping_blocks(&mut harness);

    run_from_palette(&mut harness, "analyse tool reach");
    harness.frame();
    harness.frame();

    let blocked_with_both = blocked_faces(&mut harness, 2);

    isolate(&mut harness, blocks.peg);

    let blocked_isolated = blocked_faces(&mut harness, 1);

    run_from_palette(&mut harness, "analyse tool reach");
    harness.frame();
    harness.select([]);
    harness.click(toolbar::INTERFERENCE_LABEL);
    harness.wait_until("the interference panel counts the bodies", |harness| {
        harness.shows(interference_panel::TOO_FEW)
    });

    let pair_listed = harness.shows("Plate and Peg") || harness.shows("Peg and Plate");

    harness.click_button(interference_panel::CLOSE);
    harness.click(toolbar::MEASURE_LABEL);
    harness.wait_until("the isolated body is weighed", |harness| {
        harness.shows("1000.0 mm³")
    });

    let plate_weighed = harness.shows("2000.0 mm³");
    let total_weighed = harness.shows("3000.0 mm³");

    harness.click_button(measure_panel::CLOSE);

    assert!(blocked_with_both > 0);
    assert_eq!(blocked_isolated, 0);
    assert!(!pair_listed);
    assert!(!plate_weighed);
    assert!(!total_weighed);
}

#[test]
fn a_sketch_is_offered_no_snap_on_a_body_left_out_by_isolation() {
    let mut harness = Harness::new();

    let blocks = overlapping_blocks(&mut harness);

    edit_free_sketch(&mut harness, Sketch::new(Plane::XY));

    let bodies_with_both: Vec<FeatureId> = harness
        .workspace
        .viewport
        .body_snaps()
        .steppable()
        .into_iter()
        .map(|(body, _)| body)
        .collect();

    isolate(&mut harness, blocks.plate);

    let bodies_isolated: Vec<FeatureId> = harness
        .workspace
        .viewport
        .body_snaps()
        .steppable()
        .into_iter()
        .map(|(body, _)| body)
        .collect();

    assert!(bodies_with_both.contains(&blocks.plate));
    assert!(bodies_with_both.contains(&blocks.peg));
    assert!(bodies_isolated.contains(&blocks.plate));
    assert!(!bodies_isolated.contains(&blocks.peg));
}

#[test]
fn tools_started_with_nothing_selected_offer_only_the_isolated_body() {
    let mut harness = Harness::new();

    let blocks = overlapping_blocks(&mut harness);
    let nothing = Selection::default();

    let blend_with_both =
        blend_tools::selected_edges(&harness.model, harness.drawn(), &nothing, &[]);

    isolate(&mut harness, blocks.plate);

    let offers = harness.workspace.selection_offers.refresh(
        &harness.model,
        harness.workspace.viewport.drawn(harness.model.document()),
        &nothing,
        &harness.workspace.editing,
        (&[], &[]),
    );
    let blend = offers.blend.clone();
    let shell = offers.shell.clone();
    let movement = offers.movement.clone();
    let pattern = offers.pattern.clone();
    let thread = offers.thread.clone();
    let hole = offers.hole;
    let mirror = offers.mirror.clone();
    let combine = offers.combine.clone();
    let chosen_to_combine = combine_tools::choosable(&harness.model, harness.drawn());

    assert_eq!(blend_with_both, Err(BlendError::NothingToBlend));
    assert_eq!(blend.map(|source| source.body), Ok(blocks.plate));
    assert_eq!(shell.map(|source| source.body), Ok(blocks.plate));
    assert_eq!(movement.map(|source| source.body), Ok(blocks.plate));
    assert_eq!(pattern.map(|source| source.body), Ok(blocks.plate));
    assert_eq!(thread, Ok(thread_tools::ThreadStart::ChooseFace));
    assert_eq!(hole, Ok(hole_tools::HoleStart::ChooseFace));
    assert!(matches!(
        mirror,
        Ok(mirror_tools::MirrorStart::ChooseBodies)
    ));
    assert!(combine.is_err());
    assert_eq!(chosen_to_combine, vec![blocks.plate]);
}
