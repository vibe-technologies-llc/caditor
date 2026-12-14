use serde_json::{Value, json};

use crate::mcp::{
    feature_schemas::on_edge,
    tools::{entity, object, point, reference},
    writing::MOST_ITEMS,
};

fn entities(description: &str) -> Value {
    json!({
        "type": "array",
        "items": entity(),
        "minItems": 1,
        "maxItems": MOST_ITEMS,
        "description": description
    })
}

fn expression(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

fn blend_end(description: &str) -> Value {
    json!({
        "type": "object",
        "properties": {
            "curve": entity(),
            "end": entity()
        },
        "required": ["curve", "end"],
        "additionalProperties": false,
        "description": format!("{description}: the line, arc or spline and the point ending it")
    })
}

fn body_point() -> Value {
    json!({
        "description": "A corner of a body as {body, corner: [x, y, z]}, or the centre of a round edge as {body, edge}",
        "anyOf": [
            {
                "type": "object",
                "properties": {
                    "body": reference("The body, by id or name from list_bodies"),
                    "corner": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 }
                },
                "required": ["body", "corner"],
                "additionalProperties": false
            },
            on_edge()
        ]
    })
}

fn midway_property() -> Value {
    json!({
        "type": "array",
        "items": { "type": "array", "items": body_point(), "minItems": 2, "maxItems": 2 },
        "maxItems": MOST_ITEMS,
        "description": "project: pairs of two different body points, each pair projecting the point midway between them, following both when the bodies change; the points may belong to different bodies above the sketch"
    })
}

fn corners_property() -> Value {
    json!({
        "type": "array",
        "items": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
        "maxItems": MOST_ITEMS,
        "description": "project: corners of body as [x, y, z] positions of its vertices"
    })
}

pub fn modify_sketch() -> Value {
    object(
        json!({
            "sketch": reference("The sketch, by feature id or name"),
            "operation": {
                "type": "string",
                "enum": [
                    "trim", "extend", "offset", "mirror", "rectangular_pattern", "circular_pattern",
                    "fillet", "chamfer", "move", "rotate", "scale", "project", "intersect",
                    "construction", "split", "break", "respace", "insert_control_point", "spline_degree", "tangent_handle", "tangent_circle", "blend", "gear",
                    "edit_gear", "text", "edit_text", "copy"
                ],
                "description": "trim takes pieces; extend takes curve and end or near; offset takes curves and distance; mirror takes items and about; rectangular_pattern takes items, count, spacing and optionally angle or along, symmetric, reversed, extent, rows, directions and left_out; circular_pattern takes items, center, count and optionally angle, symmetric and left_out; fillet takes corners and radius; chamfer takes corners, distance and optionally second_distance or angle; move takes items and by or to; rotate takes items and angle, optionally about; scale takes items and factor, optionally about; project takes any of: body with edges, faces, corners or outline, midway (pairs of body points, each with its own body), source_sketch (with source_curves, else the whole sketch), axes, datums, origin; intersect takes body (with a face, else the whole body), datum or plane; construction takes items and optionally construction (else switches them all the other way); split takes curve and point; break takes curves; respace takes splines; insert_control_point takes splines and optionally point (with a single spline); spline_degree takes splines (drawn from control points, open or closed) and degree (1 to 25, within one less than their points), keeping their points and letting the curve change; tangent_handle takes curve (a fit-point spline, open or closed) and point (one of its fit points) and adds a construction line from the point along the curve, held as its tangent handle, whose end sets the curve's direction and pull there; tangent_circle takes curves (two with a radius, or three) and optionally near; blend takes first and second ends and optionally continuity; gear takes optionally shape, center or at, and the gear's sizes; edit_gear takes gear (an id from get_sketch's gears) and at least one of module, teeth, pressure_angle, profile_shift, root_fillet, backlash, bore, turn, direction (a meshing gear) or chain (a sprocket), each a number or an expression naming parameters except chain; text takes content and optionally height, angle, bold, italic, align and anchor or at; edit_text takes text (an id from get_sketch's texts) and at least one of content, height, angle, bold, italic, align; remove_sketch_items removes a gear or text by its id; copy takes items, optionally from_sketch and by or to"
            },
            "pieces": {
                "type": "array",
                "minItems": 1,
                "maxItems": MOST_ITEMS,
                "items": {
                    "type": "object",
                    "properties": {
                        "curve": entity(),
                        "near": point("A position on or by the piece to trim away, between the curves crossing it")
                    },
                    "required": ["curve", "near"],
                    "additionalProperties": false
                },
                "description": "trim: the pieces to cut away, each trimmed back to the curves crossing it; a curve nothing crosses is deleted"
            },
            "curve": json!({
                "type": ["integer", "string"],
                "description": "extend: the line, arc, elliptical arc or open spline to extend to the next curve it meets"
            }),
            "end": json!({
                "type": ["integer", "string"],
                "description": "extend: the point ending the curve at the end to extend"
            }),
            "near": point("extend: a position by the end to extend, instead of end; tangent_circle: of the circles that fit, the one whose centre is nearest this position"),
            "curves": entities("offset: lines, arcs, circles, ellipses and splines, any number of chains, each side set by toward; break: the lines, arcs, elliptical arcs and control-point splines to break at every crossing with other curves and the axes; tangent_circle: the lines, circles and arcs the circle touches"),
            "whole_chain": { "type": "boolean", "description": "offset: take every curve joined end to end with the given ones, as a click on a curve does" },
            "distance": expression("offset: how far, such as \"3 mm\", negative for the other side; chamfer: how far from the corner it cuts"),
            "toward": point("offset: a position on the side to offset toward; without it the outside of a closed chain"),
            "both_sides": { "type": "string", "enum": ["round", "flat"], "description": "offset: the distance on each side, the ends joined by round arcs or flat lines" },
            "items": entities("mirror, patterns, move, rotate, scale, construction, copy: the entities to act on (curves bring their points)"),
            "about": json!({
                "type": ["integer", "string"],
                "description": "mirror: the line or axis to mirror about; rotate, scale: a point not part of what moves to turn or scale about (else the middle of what moves)"
            }),
            "count": { "type": "integer", "minimum": 2, "description": "patterns: how many, counting the original; with symmetric, how many on each side" },
            "spacing": expression("rectangular_pattern: the distance between copies, such as \"10 mm\"; with extent, from the original to the last copy"),
            "along": json!({
                "type": ["integer", "string"],
                "description": "rectangular_pattern: a line or axis the copies run along instead of an angle; the copies keep following it"
            }),
            "symmetric": { "type": "boolean", "description": "rectangular_pattern: copies on both sides of the original, count on each side; circular_pattern: copies turned both ways, angle being how far each way" },
            "reversed": { "type": "boolean", "description": "rectangular_pattern: run the copies the other way" },
            "extent": { "type": "boolean", "description": "rectangular_pattern: spacing (and that of rows and every further direction) is the distance from the original to the last copy, the copies spread evenly over it" },
            "angle": expression("text, edit_text: how far the baseline turns from the horizontal axis (0 by default); rectangular_pattern: the direction of the row from the horizontal axis (0 by default); circular_pattern: the angle the copies spread over (a full turn by default); rotate: the turn, counter-clockwise; chamfer: the cut's angle from the first curve"),
            "rows": {
                "type": "object",
                "properties": {
                    "count": { "type": "integer", "minimum": 1 },
                    "spacing": expression("The distance between rows"),
                    "angle": expression("The rows' direction, square to the first by default"),
                    "along": json!({
                        "type": ["integer", "string"],
                        "description": "A line or axis the rows step along instead of an angle"
                    }),
                    "symmetric": { "type": "boolean", "description": "Rows on both sides of the original's, count on each side" },
                    "reversed": { "type": "boolean", "description": "Step the rows the other way" }
                },
                "required": ["count", "spacing"],
                "additionalProperties": false,
                "description": "rectangular_pattern: a second direction making a grid; directions, if also given, continue from the third"
            },
            "directions": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "count": { "type": "integer", "minimum": 2 },
                        "spacing": expression("The distance between steps along this direction"),
                        "angle": expression("This direction from the horizontal axis"),
                        "along": json!({
                            "type": ["integer", "string"],
                            "description": "A line or axis this direction runs along instead of an angle"
                        }),
                        "symmetric": { "type": "boolean", "description": "Steps on both sides, count on each side" },
                        "reversed": { "type": "boolean", "description": "Step the other way" }
                    },
                    "required": ["count", "spacing"],
                    "additionalProperties": false
                },
                "description": "rectangular_pattern: further directions after the first (and rows, if given), each with an angle or along except the second, which runs square to the first by default; every combination of steps is a copy, and directions along one line or reaching one place by two routes are refused"
            },
            "left_out": {
                "type": "array",
                "items": {
                    "anyOf": [
                        { "type": "integer" },
                        { "type": "array", "items": { "type": "integer" }, "minItems": 1 }
                    ]
                },
                "description": "patterns: copies not made, the rest still tied to the original; rectangular_pattern: each copy its steps from the original along every direction in order, as [2, 1] (the original is all 0, negative on the far side with symmetric; a plain number with one direction); circular_pattern: each copy its turns from the original, 1 the first, negative the copies turned the other way with symmetric"
            },
            "center": json!({
                "type": ["integer", "string"],
                "description": "circular_pattern: the point to repeat about, or origin; gear: the point at the gear's middle (origin by default)"
            }),
            "construction": { "type": "boolean", "description": "construction: true to make the curves construction geometry, false to make them ordinary; without it every curve switches the way the first one is not" },
            "point": json!({
                "type": ["integer", "string"],
                "description": "split: the point lying on the curve between its ends where it is cut; insert_control_point: a point near where the one spline gets its new control point (else its longest stretch); tangent_handle: the fit point given the handle"
            }),
            "splines": entities("respace: fit-point splines saved before centripetal spacing; insert_control_point, spline_degree: the splines to change"),
            "degree": { "type": "integer", "minimum": 1, "maximum": 25, "description": "spline_degree: the degree to give the splines, 3 being the usual cubic" },
            "first": blend_end("blend: the end of the first curve"),
            "second": blend_end("blend: the end of the second curve"),
            "continuity": { "type": "string", "enum": ["tangent", "curvature"], "description": "blend: tangent (the default) or curvature-continuous" },
            "shape": { "type": "string", "enum": ["gear", "pair", "sprocket"], "description": "gear: one spur gear (the default), a meshing pair (two stored gears, the second following the first) or a roller chain sprocket (stored too, following its values)" },
            "at": point("gear: a position for the gear's middle, instead of center; text: a position for the anchor, instead of anchor"),
            "module": expression("gear: the pitch diameter over the number of teeth, such as \"2 mm\" (the default)"),
            "teeth": { "type": ["integer", "string"], "minimum": 1, "description": "gear: the number of teeth (20 by default); edit_gear: a whole number or an expression" },
            "pressure_angle": expression("gear: such as \"20 deg\" (the default)"),
            "profile_shift": { "type": ["number", "string"], "description": "gear: how far the teeth move out, in modules (0 by default); edit_gear: a number or an expression" },
            "root_fillet": expression("gear: the radius rounding the root of each gap, such as \"0.75 mm\" (the default); 0 for a sharp root"),
            "backlash": expression("gear: the play between meshing teeth along the pitch circle, such as \"0.1 mm\"; each gear's teeth are thinned by half of it, so two gears made with it mesh with that much play (none by default)"),
            "bore": expression("gear: the diameter of the hole in the middle (none by default)"),
            "meshing_teeth": { "type": "integer", "minimum": 1, "description": "gear with shape pair: the second gear's teeth (30 by default)" },
            "meshing_bore": expression("gear with shape pair: the second gear's hole (none by default)"),
            "meshing_direction": expression("gear with shape pair: where the second gear's middle lies from the first's, as an angle from the sketch's horizontal axis (0 deg, to the right, by default)"),
            "direction": expression("edit_gear: for a meshing gear, where its middle lies from the gear it meshes with, such as \"30 deg\""),
            "gear": { "type": ["integer", "string"], "description": "edit_gear: the id of the stored gear to change, from get_sketch's gears; a gear that meshes with another (meshes_with) takes only teeth, bore and direction, its other values follow the first gear's; a sprocket (chain) takes only chain, teeth, bore and turn" },
            "turn": expression("edit_gear: how far the gear turns about its middle, such as \"7.5 deg\""),
            "text": { "type": ["integer", "string"], "description": "edit_text: the id of the text to change, from get_sketch's texts" },
            "content": { "type": "string", "description": "text, edit_text: the letters, set in Inter; a line break starts a new line" },
            "height": expression("text, edit_text: how tall a capital letter stands, such as \"5 mm\" (the default)"),
            "bold": { "type": "boolean", "description": "text, edit_text: bold letters" },
            "italic": { "type": "boolean", "description": "text, edit_text: italic letters" },
            "align": { "type": "string", "enum": ["left", "centre", "right"], "description": "text, edit_text: how the lines sit about the anchor (left by default)" },
            "anchor": json!({
                "type": ["integer", "string"],
                "description": "text: the point the first line's baseline starts from (origin by default), instead of at"
            }),
            "chain": { "type": "string", "description": "gear with shape sprocket, or edit_gear of a sprocket: the ISO 606 chain designation such as \"08B\" (the default) or \"10A\"" },
            "from_sketch": reference("copy: the sketch to copy from, by feature id or name (this sketch by default)"),
            "corners": {
                "type": "array",
                "minItems": 1,
                "maxItems": MOST_ITEMS,
                "items": {
                    "description": "A point where two lines, arcs, elliptical arcs or splines meet, or a pair [curve, curve] meeting at their ends",
                    "oneOf": [entity(), { "type": "array", "items": entity(), "minItems": 2, "maxItems": 2 }]
                },
                "description": "fillet, chamfer: the corners to round or cut"
            },
            "radius": expression("fillet: the radius, such as \"2 mm\""),
            "second_distance": expression("chamfer: the distance along the second curve"),
            "by": point("move, copy: the offset to move or place the copy by"),
            "to": point("move: where the first point of what moves goes; copy: where the middle of the copy goes"),
            "factor": { "type": "number", "exclusiveMinimum": 0, "description": "scale: the factor, above zero" },
            "body": reference("project, intersect: the body, by id or name from list_bodies"),
            "edges": { "type": "array", "items": { "type": "string" }, "maxItems": MOST_ITEMS, "description": "project: edge keys from list_edges" },
            "faces": { "type": "array", "items": { "type": "string" }, "maxItems": MOST_ITEMS, "description": "project: face keys from list_faces, each bringing every edge around it" },
            "face": { "type": "string", "description": "intersect: one face key from list_faces, to draw only the cut through that face (the whole body without it)" },
            "corners": corners_property(),
            "midway": midway_property(),
            "source_sketch": reference("project: another sketch above this one in the tree, by feature id or name, to project curves of"),
            "source_curves": entities("project: the curves or points of source_sketch to project; without them every curve and lone point of it"),
            "axes": { "type": "array", "items": { "type": "string", "enum": ["X", "Y", "Z"] }, "maxItems": 3, "description": "project: the model's axes, each a line spanning the shown bodies or a point where the axis stands square to the sketch" },
            "datums": { "type": "array", "items": reference("A datum axis or point"), "maxItems": MOST_ITEMS, "description": "project: datum axes and points above the sketch, by feature id or name" },
            "origin": { "type": "boolean", "description": "project: the model's origin" },
            "outline": { "type": "boolean", "description": "project: the outer outline of body seen square to the sketch" },
            "datum": reference("intersect: a datum plane above the sketch, giving the construction line where it crosses the sketch"),
            "plane": { "type": "string", "enum": ["XY", "XZ", "YZ"], "description": "intersect: a principal plane, giving the construction line where it crosses the sketch" }
        }),
        &["sketch", "operation"],
    )
}
