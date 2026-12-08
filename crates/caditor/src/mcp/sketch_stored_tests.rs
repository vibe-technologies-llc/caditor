use serde_json::{Value, json};
use tempfile::TempDir;

use super::{
    feature_tests::{close, number, started},
    sketch_edit_tests::{described, extruded_area, modify, new_sketch, refused},
};

fn only(sketch: &Value, kind: &str) -> Value {
    let listed = sketch[kind]
        .as_array()
        .unwrap_or_else(|| panic!("{sketch}"));

    assert_eq!(listed.len(), 1, "{sketch}");
    listed[0].clone()
}

#[test]
fn a_drawn_gear_is_read_back_and_edited() {
    let folder = TempDir::new().unwrap();
    let mut client = started(&folder);

    let sketch = new_sketch(&mut client);

    let before = described(&mut client, &sketch);
    let drawn = modify(
        &mut client,
        &sketch,
        json!({ "operation": "gear", "teeth": 20, "module": "2 mm", "at": [5, 5] }),
    );
    let read = described(&mut client, &sketch);
    let gear = only(&read, "gears");
    let id = gear["id"].clone();
    let small_area = extruded_area(&mut client, &sketch);

    let edited = modify(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": id, "teeth": 30, "module": "3 mm", "turn": "10 deg" }),
    );
    let after = only(&described(&mut client, &sketch), "gears");
    let large_area = extruded_area(&mut client, &sketch);

    client.tool("undo", json!({}));

    let undone = only(&described(&mut client, &sketch), "gears");

    client.tool(
        "set_parameter",
        json!({ "name": "pitch", "expression": "2.5 mm" }),
    );
    modify(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": id, "module": "pitch", "teeth": "12 + 8" }),
    );

    let held = only(&described(&mut client, &sketch), "gears");

    client.tool(
        "set_parameter",
        json!({ "name": "pitch", "expression": "4 mm" }),
    );

    let followed = only(&described(&mut client, &sketch), "gears");

    let nothing = refused(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": id }),
    );
    let few = refused(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": id, "teeth": 2 }),
    );
    let fraction = refused(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": id, "teeth": 20.5 }),
    );
    let unknown = refused(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": 9999, "teeth": 20 }),
    );
    let removed = client.tool(
        "remove_sketch_items",
        json!({ "sketch": sketch, "entities": [id] }),
    );
    let gone = described(&mut client, &sketch);

    client.finish();

    assert!(before.get("gears").is_none(), "{before}");
    assert_eq!(drawn["added_gears"], json!([id]), "{drawn}");
    assert_eq!(gear["module"], "2 mm");
    assert_eq!(gear["teeth"], "20");
    assert!(gear["center"].is_u64(), "{gear}");
    assert_eq!(gear["at"], json!([5.0, 5.0]));
    assert_eq!(gear["values"]["teeth"], 20);
    assert!(close(number(&gear["values"]["module"]), 2.0), "{gear}");
    assert_eq!(edited["gear"], id);
    assert_eq!(edited["change"], "Edit spur gear");
    assert_eq!(after["module"], "3 mm");
    assert_eq!(after["teeth"], "30");
    assert_eq!(after["values"]["teeth"], 30);
    assert!(close(number(&after["values"]["turn"]), 10.0), "{after}");
    assert!(large_area > 2.0 * small_area, "{large_area} {small_area}");
    assert_eq!(undone["module"], "2 mm");
    assert_eq!(held["module"], "pitch");
    assert!(close(number(&held["values"]["module"]), 2.5), "{held}");
    assert_eq!(held["values"]["teeth"], 20);
    assert!(
        close(number(&followed["values"]["module"]), 4.0),
        "{followed}"
    );
    assert!(nothing.contains("at least one value"), "{nothing}");
    assert!(few.contains("teeth"), "{few}");
    assert!(fraction.contains("whole"), "{fraction}");
    assert!(unknown.contains("no gear"), "{unknown}");
    assert_eq!(removed["removed_gears"], json!([id]), "{removed}");
    assert!(gone.get("gears").is_none(), "{gone}");
}

fn gear_with(sketch: &Value, field: &str, present: bool) -> Value {
    sketch["gears"]
        .as_array()
        .unwrap()
        .iter()
        .find(|gear| gear.get(field).is_some() == present)
        .cloned()
        .unwrap_or_else(|| panic!("{sketch}"))
}

#[test]
fn a_drawn_pair_follows_its_first_gear_and_its_meshing_gear_takes_only_its_own_values() {
    let folder = TempDir::new().unwrap();
    let mut client = started(&folder);

    let sketch = new_sketch(&mut client);

    let drawn = modify(
        &mut client,
        &sketch,
        json!({ "operation": "gear", "shape": "pair", "teeth": 20, "meshing_teeth": 30, "at": [0, 0] }),
    );
    let read = described(&mut client, &sketch);
    let driver = gear_with(&read, "meshes_with", false);
    let partner = gear_with(&read, "meshes_with", true);
    let driver_id = driver["id"].clone();
    let partner_id = partner["id"].clone();

    modify(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": driver_id, "module": "3 mm" }),
    );

    let regenerated = gear_with(&described(&mut client, &sketch), "meshes_with", true);
    let turned = modify(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": partner_id, "teeth": 40, "direction": "45 deg" }),
    );
    let after = gear_with(&described(&mut client, &sketch), "meshes_with", true);

    let followed = refused(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": partner_id, "module": "4 mm" }),
    );
    let no_direction = refused(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": driver_id, "direction": "10 deg" }),
    );
    let undercut = refused(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": partner_id, "teeth": 8 }),
    );
    let removed = client.tool(
        "remove_sketch_items",
        json!({ "sketch": sketch, "entities": [driver_id] }),
    );
    let gone = described(&mut client, &sketch);

    client.finish();

    assert_eq!(drawn["added_gears"].as_array().unwrap().len(), 2, "{drawn}");
    assert_eq!(partner["meshes_with"], driver_id);
    assert_eq!(driver["meshing_gears"], json!([partner_id]));
    assert!(partner.get("module").is_none(), "{partner}");
    assert_eq!(partner["direction"], "0 deg");
    assert!(close(number(&partner["values"]["centre_distance"]), 50.0));
    assert!(close(number(&regenerated["values"]["module"]), 3.0));
    assert!(close(
        number(&regenerated["values"]["centre_distance"]),
        75.0
    ));
    assert_eq!(turned["gear"], partner_id);
    assert_eq!(after["teeth"], "40");
    assert_eq!(after["direction"], "45 deg");
    assert!(close(number(&after["values"]["centre_distance"]), 90.0));
    assert!(followed.contains("follows"), "{followed}");
    assert!(no_direction.contains("no direction"), "{no_direction}");
    assert!(undercut.contains("undercut"), "{undercut}");
    assert_eq!(
        removed["removed_gears"].as_array().unwrap().len(),
        2,
        "{removed}"
    );
    assert!(gone.get("gears").is_none(), "{gone}");
}

#[test]
fn a_pair_drawn_with_backlash_shares_it_and_only_the_first_gear_changes_it() {
    let folder = TempDir::new().unwrap();
    let mut client = started(&folder);

    let sketch = new_sketch(&mut client);

    modify(
        &mut client,
        &sketch,
        json!({ "operation": "gear", "shape": "pair", "teeth": 20, "meshing_teeth": 30, "backlash": "0.2 mm", "at": [0, 0] }),
    );

    let read = described(&mut client, &sketch);
    let driver = gear_with(&read, "meshes_with", false);
    let partner = gear_with(&read, "meshes_with", true);
    let driver_id = driver["id"].clone();
    let partner_id = partner["id"].clone();

    modify(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": driver_id, "backlash": "0.3 mm" }),
    );

    let followed = gear_with(&described(&mut client, &sketch), "meshes_with", true);
    let not_its_own = refused(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": partner_id, "backlash": "0.1 mm" }),
    );
    let pointed = refused(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": driver_id, "backlash": "5 mm" }),
    );

    client.finish();

    assert_eq!(driver["backlash"], "0.2 mm");
    assert!(
        close(number(&driver["values"]["backlash"]), 0.2),
        "{driver}"
    );
    assert!(partner.get("backlash").is_none(), "{partner}");
    assert!(
        close(number(&partner["values"]["backlash"]), 0.2),
        "{partner}"
    );
    assert!(
        close(number(&followed["values"]["backlash"]), 0.3),
        "{followed}"
    );
    assert!(not_its_own.contains("follows"), "{not_its_own}");
    assert!(pointed.contains("thins the teeth to a point"), "{pointed}");
}

#[test]
fn drawn_text_is_read_back_and_edited() {
    let folder = TempDir::new().unwrap();
    let mut client = started(&folder);

    let sketch = new_sketch(&mut client);

    let drawn = modify(
        &mut client,
        &sketch,
        json!({
            "operation": "text",
            "content": "Hello",
            "height": "8 mm",
            "angle": "15 deg",
            "bold": true,
            "align": "centre",
            "at": [10, 20]
        }),
    );
    let text = only(&described(&mut client, &sketch), "texts");
    let id = text["id"].clone();
    let area = extruded_area(&mut client, &sketch);

    let edited = modify(
        &mut client,
        &sketch,
        json!({ "operation": "edit_text", "text": id, "content": "Hello\nworld", "height": "4 mm", "bold": false, "italic": true, "align": "right" }),
    );
    let after = only(&described(&mut client, &sketch), "texts");
    let smaller_area = extruded_area(&mut client, &sketch);

    client.tool("undo", json!({}));

    let undone = only(&described(&mut client, &sketch), "texts");

    let origin = modify(
        &mut client,
        &sketch,
        json!({ "operation": "text", "content": "Origin" }),
    );
    let blank = refused(
        &mut client,
        &sketch,
        json!({ "operation": "text", "content": "   " }),
    );
    let both = refused(
        &mut client,
        &sketch,
        json!({ "operation": "text", "content": "x", "anchor": "origin", "at": [1, 1] }),
    );
    let flat = refused(
        &mut client,
        &sketch,
        json!({ "operation": "text", "content": "x", "height": "0 mm" }),
    );
    let nothing = refused(
        &mut client,
        &sketch,
        json!({ "operation": "edit_text", "text": id }),
    );
    let unknown = refused(
        &mut client,
        &sketch,
        json!({ "operation": "edit_text", "text": 9999, "bold": true }),
    );
    let removed = client.tool(
        "remove_sketch_items",
        json!({ "sketch": sketch, "entities": [id] }),
    );
    let remaining = described(&mut client, &sketch);

    client.finish();

    assert_eq!(drawn["change"], "Draw text");
    assert_eq!(drawn["added_texts"], json!([id]), "{drawn}");
    assert_eq!(text["content"], "Hello");
    assert_eq!(text["height"], "8 mm");
    assert_eq!(text["bold"], true);
    assert_eq!(text["italic"], false);
    assert_eq!(text["align"], "centre");
    assert_eq!(text["at"], json!([10.0, 20.0]));
    assert!(close(number(&text["values"]["height"]), 8.0), "{text}");
    assert!(close(number(&text["values"]["angle"]), 15.0), "{text}");
    assert!(area > 0.0);
    assert_eq!(edited["text"], id);
    assert_eq!(edited["change"], "Edit text");
    assert_eq!(after["content"], "Hello\nworld");
    assert_eq!(after["height"], "4 mm");
    assert_eq!(after["bold"], false);
    assert_eq!(after["italic"], true);
    assert_eq!(after["align"], "right");
    assert!(smaller_area > 0.0);
    assert_eq!(undone["content"], "Hello");
    assert_eq!(origin["added_texts"].as_array().unwrap().len(), 1);
    assert!(blank.contains("letter"), "{blank}");
    assert!(both.contains("not both"), "{both}");
    assert!(flat.contains("height"), "{flat}");
    assert!(nothing.contains("at least one value"), "{nothing}");
    assert!(unknown.contains("no text"), "{unknown}");
    assert_eq!(removed["removed_texts"], json!([id]), "{removed}");
    assert_eq!(
        remaining["texts"].as_array().unwrap().len(),
        1,
        "{remaining}"
    );
}

#[test]
fn a_drawn_sprocket_is_read_back_with_its_chain_and_edited_for_chain_teeth_bore_and_turn() {
    let folder = TempDir::new().unwrap();
    let mut client = started(&folder);

    let sketch = new_sketch(&mut client);

    let drawn = modify(
        &mut client,
        &sketch,
        json!({ "operation": "gear", "shape": "sprocket", "teeth": 18, "chain": "10b", "bore": "12 mm", "at": [5, 5] }),
    );
    let read = described(&mut client, &sketch);
    let sprocket = only(&read, "gears");
    let id = sprocket["id"].clone();
    let small_area = extruded_area(&mut client, &sketch);

    let edited = modify(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": id, "teeth": 36, "chain": "12B", "turn": "9 deg" }),
    );
    let after = only(&described(&mut client, &sketch), "gears");
    let large_area = extruded_area(&mut client, &sketch);

    client.tool("undo", json!({}));

    let undone = only(&described(&mut client, &sketch), "gears");

    let spur_value = refused(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": id, "module": "3 mm" }),
    );
    let direction = refused(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": id, "direction": "10 deg" }),
    );
    let unknown = refused(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": id, "chain": "99Z" }),
    );
    let few = refused(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": id, "teeth": 5 }),
    );
    let removed = client.tool(
        "remove_sketch_items",
        json!({ "sketch": sketch, "entities": [id] }),
    );
    let gone = described(&mut client, &sketch);

    modify(
        &mut client,
        &sketch,
        json!({ "operation": "gear", "teeth": 20, "at": [0, 0] }),
    );

    let spur = only(&described(&mut client, &sketch), "gears");
    let no_chain = refused(
        &mut client,
        &sketch,
        json!({ "operation": "edit_gear", "gear": spur["id"].clone(), "chain": "08B" }),
    );

    client.finish();

    assert_eq!(drawn["change"], "Draw sprocket");
    assert_eq!(drawn["added_gears"], json!([id]), "{drawn}");
    assert_eq!(sprocket["chain"], "10B");
    assert_eq!(sprocket["teeth"], "18");
    assert_eq!(sprocket["bore"], "12 mm");
    assert!(sprocket.get("module").is_none(), "{sprocket}");
    assert_eq!(sprocket["at"], json!([5.0, 5.0]));
    assert_eq!(sprocket["values"]["chain"], "10B");
    assert_eq!(sprocket["values"]["teeth"], 18);
    assert!(
        sprocket["values"]["pitch_diameter"].is_number(),
        "{sprocket}"
    );
    assert_eq!(edited["gear"], id);
    assert_eq!(edited["change"], "Edit sprocket");
    assert_eq!(after["chain"], "12B");
    assert_eq!(after["teeth"], "36");
    assert!(close(number(&after["values"]["turn"]), 9.0), "{after}");
    assert!(large_area > 2.0 * small_area, "{large_area} {small_area}");
    assert_eq!(undone["chain"], "10B");
    assert!(spur_value.contains("sprocket"), "{spur_value}");
    assert!(direction.contains("no direction"), "{direction}");
    assert!(unknown.contains("roller chain"), "{unknown}");
    assert!(few.contains("teeth"), "{few}");
    assert_eq!(removed["removed_gears"], json!([id]), "{removed}");
    assert!(gone.get("gears").is_none(), "{gone}");
    assert!(no_chain.contains("not a sprocket"), "{no_chain}");
}
