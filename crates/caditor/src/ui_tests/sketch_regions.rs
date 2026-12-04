use caditor_document::{FeatureId, RegionChoice};
use caditor_geometry::{Plane, Point2};
use caditor_kernel::RegionKey;
use caditor_render::Layer;
use caditor_sketch::Sketch;
use egui::{Key, Modifiers};

use super::{Harness, edit_free_sketch, rectangle};
use crate::{
    scene_palette,
    selection::{Pickable, PrincipalPlane},
};

const OUTSIDE_THE_FIRST: Point2 = Point2::new(13.0, 13.0);
const OUTSIDE_THE_SECOND: Point2 = Point2::new(3.0, 3.0);
const OVERLAP: Point2 = Point2::new(8.0, 8.0);
const L_SHAPED_AREA: f64 = 84.0;
const OVERLAP_AREA: f64 = 16.0;
const DEPTH: f64 = 10.0;

fn crossing_squares(harness: &mut Harness) -> FeatureId {
    let mut sketch = Sketch::new(Plane::XY);

    rectangle(&mut sketch, Point2::new(0.0, 0.0), Point2::new(10.0, 10.0));
    rectangle(&mut sketch, Point2::new(6.0, 6.0), Point2::new(16.0, 16.0));
    edit_free_sketch(harness, sketch)
}

fn region_holding(harness: &Harness, sketch: FeatureId, point: Point2) -> RegionKey {
    crate::selection::sketch_regions(harness.model.evaluation(), sketch)
        .expect("the sketch has regions")
        .iter()
        .find(|region| region.region.contains(point))
        .map(|region| region.region.key())
        .expect("a region holds the point")
}

fn sketch_region(harness: &Harness, sketch: FeatureId, point: Point2) -> Pickable {
    Pickable::SketchRegion {
        feature: sketch,
        region: region_holding(harness, sketch, point),
    }
}

fn sketch_regions_offered(harness: &mut Harness) -> usize {
    harness
        .built()
        .picks
        .pickables()
        .filter(|pickable| matches!(pickable, Pickable::SketchRegion { .. }))
        .count()
}

fn extrude_selection(harness: &mut Harness) -> FeatureId {
    harness.click("Extrude");
    harness.settle();
    harness
        .workspace
        .editing
        .solid()
        .expect("the extrusion is open")
}

fn chosen_keys(harness: &Harness, extrude: FeatureId) -> Vec<RegionKey> {
    let RegionChoice::Chosen(references) = harness.solid(extrude).regions() else {
        panic!("the extrusion sweeps every region");
    };
    references.iter().map(|reference| reference.key()).collect()
}

#[test]
fn the_area_one_square_leaves_outside_another_is_picked_in_the_sketch_and_extruded_alone() {
    let mut harness = Harness::new();

    let sketch = crossing_squares(&mut harness);
    let outside = sketch_region(&harness, sketch, OUTSIDE_THE_FIRST);

    let offered = sketch_regions_offered(&mut harness);

    harness.hover_pickable(Plane::XY, OUTSIDE_THE_FIRST, outside);

    let hovered = harness.built();
    let hovered_fill = hovered
        .scene
        .fills()
        .find(|fill| fill.pick == hovered.picks.id_of(outside))
        .expect("the region is drawn");

    harness.click_pickable(Plane::XY, OUTSIDE_THE_FIRST, outside);

    let selected: Vec<Pickable> = harness.workspace.viewport.selection().iter().collect();

    assert_eq!(offered, 3);
    assert_eq!(hovered_fill.layer, Layer::Front);
    assert_ne!(
        hovered_fill.color,
        scene_palette::STANDARD.closed_region,
        "hovering tints the area under the pointer"
    );
    assert_eq!(selected, [outside]);

    let extrude = extrude_selection(&mut harness);

    assert_eq!(
        chosen_keys(&harness, extrude),
        [region_holding(&harness, sketch, OUTSIDE_THE_FIRST)]
    );
    assert!(
        (harness.body_volume(extrude) - L_SHAPED_AREA * DEPTH).abs() < 1.0,
        "{}",
        harness.body_volume(extrude)
    );
}

#[test]
fn shift_adds_the_overlap_to_a_picked_area_and_both_extrude_as_one() {
    let mut harness = Harness::new();

    let sketch = crossing_squares(&mut harness);
    let outside = sketch_region(&harness, sketch, OUTSIDE_THE_FIRST);
    let overlap = sketch_region(&harness, sketch, OVERLAP);

    harness.click_pickable(Plane::XY, OUTSIDE_THE_FIRST, outside);
    harness.hold(Modifiers::SHIFT);
    harness.click_pickable(Plane::XY, OVERLAP, overlap);
    harness.hold(Modifiers::NONE);

    let selected = harness.workspace.viewport.selection().len();
    let extrude = extrude_selection(&mut harness);

    assert_eq!(selected, 2);
    assert_eq!(chosen_keys(&harness, extrude).len(), 2);
    assert!(
        (harness.body_volume(extrude) - (L_SHAPED_AREA + OVERLAP_AREA) * DEPTH).abs() < 1.0,
        "{}",
        harness.body_volume(extrude)
    );
}

#[test]
fn regions_are_picked_only_with_the_select_tool() {
    let mut harness = Harness::new();

    crossing_squares(&mut harness);

    let selecting = sketch_regions_offered(&mut harness);

    harness.use_tool(Key::L);

    let drawing = sketch_regions_offered(&mut harness);

    assert_eq!(selecting, 3);
    assert_eq!(drawing, 0);
}

#[test]
fn a_chosen_region_of_an_open_extrusion_is_picked_in_front_of_its_preview() {
    let mut harness = Harness::new();

    let sketch = crossing_squares(&mut harness);
    let outside = sketch_region(&harness, sketch, OUTSIDE_THE_FIRST);

    harness.click_pickable(Plane::XY, OUTSIDE_THE_FIRST, outside);

    let extrude = extrude_selection(&mut harness);
    let other = region_holding(&harness, sketch, OUTSIDE_THE_SECOND);
    let chosen = Pickable::Region {
        feature: extrude,
        region: region_holding(&harness, sketch, OUTSIDE_THE_FIRST),
    };

    let built = harness.built();
    let chosen_fill = built
        .scene
        .fills()
        .find(|fill| fill.pick == built.picks.id_of(chosen))
        .expect("the chosen region is drawn");

    assert_eq!(chosen_fill.layer, Layer::Front);

    harness.click_pickable(
        Plane::XY,
        OUTSIDE_THE_SECOND,
        Pickable::Region {
            feature: extrude,
            region: other,
        },
    );
    harness.settle();

    assert_eq!(chosen_keys(&harness, extrude).len(), 2);
    assert!(
        (harness.body_volume(extrude) - 2.0 * L_SHAPED_AREA * DEPTH).abs() < 1.0,
        "{}",
        harness.body_volume(extrude)
    );

    harness.click_pickable(Plane::XY, OUTSIDE_THE_FIRST, chosen);
    harness.settle();

    assert_eq!(chosen_keys(&harness, extrude), [other]);
}

#[test]
fn a_shown_sketch_offers_its_regions_like_faces_once_editing_ends() {
    let mut harness = Harness::new();

    let sketch = crossing_squares(&mut harness);

    harness.click("Finish sketch");
    harness.settle();

    let outside = sketch_region(&harness, sketch, OUTSIDE_THE_FIRST);

    let offered = sketch_regions_offered(&mut harness);

    harness.click_pickable(Plane::XY, OUTSIDE_THE_FIRST, outside);

    let built = harness.built();
    let fill = built
        .scene
        .fills()
        .find(|fill| fill.pick == built.picks.id_of(outside))
        .expect("the region is drawn outside the sketch");
    let selected: Vec<Pickable> = harness.workspace.viewport.selection().iter().collect();

    assert_eq!(harness.editing(), None);
    assert_eq!(offered, 3);
    assert_eq!(fill.layer, Layer::Model, "a body in front still hides it");
    assert_eq!(selected, [outside]);

    let extrude = extrude_selection(&mut harness);
    let offered_while_open = sketch_regions_offered(&mut harness);

    assert_eq!(
        chosen_keys(&harness, extrude),
        [region_holding(&harness, sketch, OUTSIDE_THE_FIRST)]
    );
    assert_eq!(offered_while_open, 0);
}

#[test]
fn clearing_the_chosen_regions_leaves_none_until_one_is_clicked() {
    let mut harness = Harness::new();

    let sketch = crossing_squares(&mut harness);
    let outside = sketch_region(&harness, sketch, OUTSIDE_THE_FIRST);

    harness.click_pickable(Plane::XY, OUTSIDE_THE_FIRST, outside);

    let extrude = extrude_selection(&mut harness);

    harness.key(Key::R, Modifiers::ALT | Modifiers::SHIFT);
    harness.settle();
    harness.settle();

    assert!(chosen_keys(&harness, extrude).is_empty());
    assert_eq!(
        harness
            .model
            .evaluation()
            .feature(extrude)
            .map(|status| status.state.clone()),
        Some(caditor_document::FeatureState::Waiting(
            caditor_document::MissingInput::Regions { sketch }
        )),
        "an extrusion of no region waits for one"
    );
    assert!(!harness.shows(crate::solid_panel::CLEAR_REGIONS));

    let other = region_holding(&harness, sketch, OUTSIDE_THE_SECOND);

    harness.click_pickable(
        Plane::XY,
        OUTSIDE_THE_SECOND,
        Pickable::Region {
            feature: extrude,
            region: other,
        },
    );
    harness.settle();

    assert_eq!(chosen_keys(&harness, extrude), [other]);

    harness.click(crate::solid_panel::CLEAR_REGIONS);
    harness.settle();

    assert!(chosen_keys(&harness, extrude).is_empty());

    harness.key(Key::Z, Modifiers::COMMAND);
    harness.settle();

    assert_eq!(chosen_keys(&harness, extrude), [other]);
}

#[test]
fn selected_sketch_regions_read_their_area_and_section_in_measure_and_the_status_bar() {
    let mut harness = Harness::new();

    let sketch = crossing_squares(&mut harness);
    let outside = sketch_region(&harness, sketch, OUTSIDE_THE_FIRST);
    let overlap = sketch_region(&harness, sketch, OVERLAP);

    harness.select([outside]);
    harness.settle();

    let status_area = harness.shows_containing("Area 84.00 mm²");

    harness.workspace.measure.toggle();
    harness.wait_until("the region is measured", |harness| {
        harness.shows("84.00 mm²")
    });

    let perimeter_shown = harness.shows("40.000 mm");
    let principal_shown = harness.shows("Principal angle from x");

    harness.select([outside, overlap]);
    harness.wait_until("both regions are measured as one", |harness| {
        harness.shows("100.00 mm²")
    });

    assert!(status_area);
    assert!(perimeter_shown);
    assert!(principal_shown);
    assert!(harness.shows_containing("› 2 regions"));
    assert!(harness.shows("11.000, 11.000, 0.000 mm"));
    assert!(harness.shows("833.3 mm⁴"));
    assert!(!harness.shows(crate::measure::TOO_MANY));
    assert!(!harness.shows(crate::measure::UNMEASURABLE));
}

#[test]
fn a_sketch_region_and_another_item_say_why_there_is_no_between_reading() {
    let mut harness = Harness::new();

    let sketch = crossing_squares(&mut harness);
    let outside = sketch_region(&harness, sketch, OUTSIDE_THE_FIRST);

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();
    harness.workspace.measure.toggle();
    harness.select([outside, Pickable::Plane(PrincipalPlane::Xy)]);
    harness.wait_until("the region is measured", |harness| {
        harness.shows("84.00 mm²")
    });

    assert!(harness.shows_containing("no distance or angle to another item"));
    assert!(!harness.shows(crate::measure::BETWEEN_TITLE));
}

#[test]
fn extruding_again_after_one_part_of_a_sketch_sweeps_only_the_parts_left_so_each_tapers_alone() {
    let mut harness = Harness::new();
    let mut sketch = Sketch::new(Plane::XY);

    rectangle(&mut sketch, Point2::new(0.0, 0.0), Point2::new(10.0, 10.0));
    rectangle(&mut sketch, Point2::new(20.0, 0.0), Point2::new(30.0, 10.0));

    let sketch = edit_free_sketch(&mut harness, sketch);
    let first_part = Point2::new(5.0, 5.0);
    let second_part = Point2::new(25.0, 5.0);

    let first = sketch_region(&harness, sketch, first_part);

    harness.click_pickable(Plane::XY, first_part, first);

    let first_extrusion = extrude_selection(&mut harness);

    harness.select([]);

    let second_extrusion = extrude_selection(&mut harness);

    assert_ne!(second_extrusion, first_extrusion);
    assert_eq!(
        chosen_keys(&harness, second_extrusion),
        [region_holding(&harness, sketch, second_part)]
    );
}
