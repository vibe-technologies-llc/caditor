# Extrude

{command:model.extrude} sweeps the closed regions of a sketch straight out of its plane into a
body, or cuts them into one.

## Choosing what to extrude

- With the sketch being edited, or curves or regions of one sketch selected, it extrudes that
  sketch. Selected regions alone are swept; selecting curves that close up sweeps what they
  enclose.
- With flat faces of one body selected that lie in one plane, it extrudes them outward together,
  through a hidden sketch that follows their edges. A revolved face that looks flat but is a
  shallow cone, because the sketch line that made it is a little off square to the axis, is
  refused saying how far it slopes: constrain that line Horizontal or Vertical and it becomes
  flat.
- With nothing selected, it takes the last sketch not yet swept. When features already sweep
  some of its regions, only the remaining ones are taken, so each part of a sketch can be
  extruded on its own with its own taper and distance.

When Extrude is run from its key, the palette or a menu, its **Distance** field is selected, so
typing a number sets the distance at once; clicking the button leaves the focus where it was.

In the open panel, click regions in the view to add or leave them out (Shift adds without
leaving the others out), {command:model.clear_chosen_regions} starts from none and
{command:model.select_all_regions}, or **Select all** beside the count of chosen regions, takes
every closed region of the sketch at once. Taking them all is the panel's **All closed**: a
closed region drawn in the sketch later is taken too, while a region inside another (a hole) stays
a hole. While the panel is open, right-clicking another sketch in the feature tree offers **Take
all regions of** it, which switches the extrusion to that sketch with every region; choosing a
sketch from the panel's **Sketch** list does the same.

A sketch placed on a flat face of a body also takes the edges of that face (and of any other flat
face of the body in the same plane) into account, without adding them to the sketch: where they
cross or lie inside its closed shapes, the shapes are cut into pieces. A circle drawn across a
window of a plate offers the part inside the window and the part on the material as two regions,
so you can pick just one of them, or several to sweep them together. Pieces outside every shape of
the sketch are never offered.

A chosen piece follows changes to the body as long as its edges are there. If they are gone, for
example because the window was filled in or the sketch moved off the face, the extrusion fails
saying so; choose the regions again. Extrusions made before a sketch was cut keep sweeping the
whole regions they chose, shown with every piece lit. A sketch on a plane that is only level with
a face is not cut by its edges; place it on the face itself.

## Extent

- **One side** runs to an end; **Symmetric** runs the same distance both ways; **Two sides** gives
  each side its own end.
- Each end is a **Distance**, **Through all**, **Up to next** (the next face of the body it
  changes), **Up to face** (a face or plane you select, or a plane picked from the list that
  appears under the end) or **Up to body** (a body you select, of any kind of result). With nothing
  selected, Up to face and Up to body ask you to click one; with a selection that cannot serve,
  such as a plane or body made later in the tree, they are disabled and say why.
- **Up to body** runs until the profile has passed wholly through the body: each part of the end
  stops where that part of the profile last leaves the body, following the body's far side, flat
  or curved, wherever it starts (before the body or inside it). It works for a new body, a join, a
  cut or an intersection, on one side or each side of Two sides. A body the profile never meets
  ahead of the sketch, or one part of the profile passes beside, is refused in words.
- A cut whose distance reaches more than ten times the size of the bodies it cuts offers **Cut
  through all instead**, which keeps cutting through however the bodies grow.
- **Past the face** moves an Up to next, Up to face or Up to body end beyond the face it reaches,
  or short of it when negative. Where the face is curved, Up to next meets several faces at
  different heights, or the end runs up to a body, the whole end moves along the extrusion by that
  distance, and a taper allows no offset there. It must stay less than the extrusion is long. An
  Up to body end has no arrow for it; type the offset.
- Up to next follows a curved next face, or several faces at different heights, and Up to face
  takes a curved face, on either side of Two sides.
- While it is open, drag the arrow at the end in the view to change its distance. It stands over the
  regions the extrusion sweeps, not the rest of the sketch. A named
  distance keeps its name; one that follows other parameters does not drag (see
  [parameters](parameters)). An arrow at the edge of the end drags the **Taper**, one standing on
  an Up to face or Up to next end drags how far it goes past the face (Up to next only when the
  first face it meets is flat and square to the sketch), and a thin wall has an arrow for its
  **Thickness**, which dragged back through the curves switches the wall between Inside and
  Outside.
- A dragged arrow stops on a corner, an edge's middle, a round edge's centre, the origin, a datum
  point or a visible sketch point under the pointer when the arrow nears its level, or at once when
  the pointer leaves the arrow's line to reach for it, so dragging along the arrow over holes and
  corners goes where the pointer is; it pulls to a face or plane it passes, flat or curved, stopping
  where its line meets the face or plane (on a cylinder, the side nearer the pointer); the readout
  says what it stopped at. Hold Ctrl to drag freely. With the pointer on an arrow, type a value and
  press Enter to set that field exactly (typing a negative value on a reversible arrow flips it, just
  like dragging back past zero); with the pointer anywhere else, typing sets the distance (or the
  offset, wall thickness or taper when the end is not a distance), as the line under the view says.
  It is previewed as you type, and Escape leaves it as it was. A value the field itself would refuse,
  such as zero, is refused there too, saying why.
- {command:model.reverse_direction} sends a one-sided extrusion the other way, like the panel's
  **Reverse direction**.
- Typing a **negative distance** on one side goes the other way. The distance becomes its positive
  value and the extrusion is reversed in the same change. An **Add** or **Remove** then follows where
  it now goes: into its body it removes, out of it it adds. So a sketch on a top face that grew up
  cuts down into the body, a cut turned back out of it adds, and an addition lying inside its body
  turned out of it keeps adding. The panel works this out while you type, so the preview appears a
  moment after the minus sign, and Enter enters what was previewed (pressed before it is worked
  out, it waits and enters the value as soon as it is). A notice says what changed. A new body or an intersection only reverses. An expression that comes out
  negative, such as `-depth` or `width - 30`, keeps its parameters (`depth`, `-(width - 30)`). It is one
  undo, and dragging the arrow back through its start does the same. Symmetric and two-sided
  distances, and zero, are refused. The flip happens when the value is typed: if a parameter later
  makes the distance negative, the extrusion fails and says to enter a distance above zero, rather than
  flipping again.

**Start** begins at the sketch plane, an offset from it, or another face or plane (a face you
select or click, or a plane picked from the **Starts at** list), and the
distance arrows stand at the ends measured from there. **Taper** angles the sides inward or
outward; a region made of one whole closed spline or ellipse cannot take one, but any outline
of several pieces can.

**Direction** runs the extrusion square to the sketch, or **Along an edge or axis**: a straight
edge, sketch line or axis you select, measuring the distance along it. Every end works along it,
Up to next and a curved face too, finding the face the outline meets as it leans, and its distance
arrow runs along that direction in the view. A taper
along a direction is measured from it: the outline steps in by the taper for every unit travelled
along the direction, keeping its shape in each slice parallel to the sketch, so a side running
along the lean slopes by the taper from the direction and one facing the lean a little less.

## Result

- **New body**, **Add** to a body, **Remove from body** (a cut) or **Intersect with body**.
- Under **Body**, the body the extrusion changes is chosen from the list, with the body you have
  selected (**Use selected**) or by clicking it in the view (**Choose in the view**). A cut also has
  **Also cuts**: a list of further bodies it cuts through, to which clicking a body in the view adds
  it, and clicking it again leaves it out.
- **Separate pieces**, offered for a new body: **One body** keeps shapes that do not touch as one
  body of several pieces; **A body each** makes every separate piece a body of its own, listed
  under Bodies, each shown, hidden, coloured, renamed and used by later features on its own. The
  [preferences](preferences) say which a new extrusion starts with. Draw several shapes, take all
  their regions and extrude with A body each to get one body per shape.
- A body made this way is named after the extrusion and the sketch curve that drew it, such as
  "Extrude 1 (Line 5)", or after the gear or text that drew it, such as "Extrude 1 (Gear 3)", until
  you rename it, and keeps following that curve: moving the shapes or
  drawing new ones never hands a later fillet or cut to another piece, and a new shape becomes a
  new body. Pieces that grow together into one keep the body of the one whose curve was drawn
  first. A piece whose curves are deleted is gone, and the features using it fail saying so,
  with the fix to draw it again or choose another body. While later features use the bodies, the
  setting cannot go back to one body.
- A new extrusion adds to the body it reaches, overlapping or touching it, else makes a new body;
  reaching several, it adds to the one it overlaps most, and a notice names the body it met. With
  faces of a body selected along with the sketch, it adds to that body. The **Result** row changes
  what was chosen.
- A sketch on a face of a body cuts into that body by default, unless the shape was drawn off the
  body (a notice says so, and the extrusion makes a new body instead) or spans the whole face (a
  polygon larger than the pipe it sits on, where it adds outward instead). A cut whose default distance
  more than clears the body starts as **Through all**, and a notice says so. When there was no time
  to tell where the sketch reaches, it cuts, and a notice says that too.
- A hidden body is never cut by default, since you could not see the cut. A sketch on a face of a
  hidden body goes by the shown body whose face it lies on instead, as a sketch on that body's face
  would, and a notice names both; with no shown body there it is not a cut at all. Switching
  **Result** to Remove, Add or Intersect from a new body takes the same body: the shown one under
  the sketch, else the last shown body.
- A new extrusion that would run away from a body but would reach it the other way points toward it
  and adds to it, and a notice says so. One that already reaches a body is never turned, unless it
  would meet the body only along an edge, which cannot be joined: a ring drawn round the top of a
  boss hangs down from its rim instead, or, when neither way joins, makes a new body.
- **Fill**: Solid fills the regions; **Thin wall** makes a wall of the sketch's curves with a
  thickness, inside, outside or centred. A sketch of open curves starts as a thin wall.

The **Sketch** row names the sketch swept, with a button beside it to edit that sketch (disabled, saying why, while the sketch is suppressed or
below the rollback bar); so does {command:model.edit_sketch} on a face the extrusion made.

A new extrusion starts from the distance last set on one, and every other tool that starts from a
value likewise from the last one used, kept between sessions: fillet, chamfer, shell, hole, a
thin wall's thickness, a revolve's angle, a pipe's size and bend, a rib's thickness, an offset
face's distance, and a pattern's count and spacing. A value naming a parameter the model lacks
falls back to the usual starting value.

All distances and angles take [expressions](expressions). See also [Revolve](revolve).
