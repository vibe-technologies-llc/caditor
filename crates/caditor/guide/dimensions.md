# Dimensions

Dimensions fix sizes: lengths, distances, angles, radii and diameters. A new dimension starts at
the size drawn, and its value field opens at once; type a value or an [expression](expressions),
for example `width / 2` or `30 deg`.

## Smart dimension

{command:sketch.dimension} picks the right dimension from what you click:

- A line gives its length, a circle its diameter (outside the circle) or radius (inside it) and an arc its radius.
- Two lines that are not parallel give the angle between them.
- An ellipse alone gives its major and minor radii; with a point or any other curve, the
  distance between them, measured where they come closest. An elliptical arc and a line sharing
  an end give the angle between them.
- Anything else gives the distance between the two items, the origin and axes included.

What is already selected when the tool starts counts as clicked: with one item selected it waits
for the second, and with two that make a dimension it adds that dimension at once and opens its
value. A selection it cannot dimension is let go.

Smart dimension also takes a corner, the centre of a round edge or an edge of a body made before
the sketch, where it falls on the sketch plane, labelled for example "Edge of Base", clicked or
reached with {command:view.highlight_next} and picked with {command:view.activate_highlighted}. It is
[projected](project-and-intersect) into the sketch with the dimension, and one undo takes both
away.

Clicking two points, or a lone line, waits for a third click that places the dimension: above or
below gives the horizontal distance, beside them the vertical one, elsewhere the aligned one. A
point or circle and a slanted line, or two circles whose centres are not level or upright, wait
the same way: the horizontal distance of a point from a line is measured to where the line crosses
the level through the point, and a circle's from its centre. For an arc, placing it beyond the arc gives its
length; inside it, close to the arc gives its radius (as does off its sweep), further in its
diameter and near its centre its sweep, so a radius or diameter can be placed on an arc of any
sweep. A live preview follows the pointer, and clicking places the dimension's label there. The prompt says what the click would add. Enter adds the dimension of a
single pick, and Escape lets go of the picks; changing to another tool lets go of them too.

The card at the foot of the settings panel also adds each dimension on its own, once geometry it
fits is selected: Distance, Horizontal
distance, Vertical distance, Angle, Radius and Diameter. Horizontal and Vertical distance take two
points, a line's ends, a point or circle and a line, or two circles or arcs (their centres); a line
running the way the distance is measured is refused, since it never crosses the level or upright
through the other item.

## Changing a dimension

Double-click its label to edit the value; drag the label to move it; right-click the label to switch between driving and reference, or delete it. Typing `name = value` names
the value as a [parameter](parameters) that other values can use. The sketch's
settings list every dimension too, and the **⋯** button of each makes it a reference or deletes it.

A dimension too short for its arrows has them drawn outside its extension lines, pointing in, each
with a short stub of line beyond it; one too short for its value has the value beside an arrow, on
the line run on under it, the right-hand end unless you placed the label nearer the other. An angle
or arc too short does the same along its arc, and a circle too small for an arrow inside it takes
its arrows from outside; exported drawings and sketches do the same.

Zoomed far out, a dimension of something only a few pixels across shrinks to a small dot on it;
hover the dot to read the dimension, click it to select it and show its label, or double-click it
to edit the value. A dimension that measures nothing (two points in one place), a selected or
highlighted one and one in conflict always keep their label.

When a dense sketch puts too many dimensions, constraint glyphs or open-end marks in view at once,
caditor hides the crowded ones automatically so the geometry stays readable; conflicting marks and
the marks on selected geometry still show. Zoom in to bring them back, select geometry to see its
marks, or click the canvas notice (or run {command:view.toggle_auto_hide_marks}) to show them all.

Dimension values are drawn over the sketch's lines, constraint marks and other dimensions, so
their text is never crossed. While you draw, or another tool points at something a value lies on,
that value steps aside until the pointer leaves it, so the point or snap beneath it shows.

## Reference dimensions

A dimension measuring a size the sketch already holds, on geometry fully held or not (the width
across a rectangle from its dimensioned side, while the rectangle can still move), only shows the
measured size, in parentheses; it is a reference. {command:sketch.toggle_constraint_active} makes it drive the
geometry instead, or turns a driving dimension into a reference.

On a very large sketch caditor works this out in the background, so the new dimension appears, and
its value opens for typing, a moment after you add it while everything else keeps responding.

A dimension added while the model is still recomputing waits for it ("waiting for the model to
recompute") and is measured on the new geometry, so a size you changed a moment ago is never
dimensioned from the old one. If the recompute was cancelled or stopped, the dimension is refused
and says to recompute first.

{command:sketch.toggle_first_dimension_scales} makes the first dimension of an unconstrained
drawing scale the whole sketch, which sizes a traced or imported outline in one step.
