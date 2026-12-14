# Revolve

{command:model.revolve} turns the closed regions of a sketch about an axis into a body, or cuts
them into one.

The axis is the line, construction line, sketch axis, datum axis, principal axis, straight edge or
round face selected last; select it together with the sketch before choosing Revolve. In the
panel the **Axis** list offers the sketch's axes and lines and the principal, datum and coordinate
system axes (one not lying in the sketch plane is offered greyed, saying why);
{command:model.use_selected_axis} or Choose in the view changes it too.

The **Sketch** row has a button beside it to edit the sketch revolved, and
{command:model.edit_sketch} does the same from a face the revolve made.

With flat faces of one body selected that lie in one plane, and an axis, straight edge or round
face selected with them, Revolve turns those faces about it and adds the result to their body,
through a hidden sketch that follows their edges.

## Extent

- **Full turn**, **One side** by an angle, **Symmetric** both ways, or **Two sides** each with its
  own angle. A new revolve turns by the one-sided angle last set on a revolve, kept between
  sessions, or a full turn when the last was set back to one. Two angles together may not pass a full turn. While the revolve is open, an arrow at
  each end of the turn drags its angle in steps of 5°, or onto a corner, an edge's middle or a
  round edge's centre under the pointer, turning that end until it passes through the point
  (hold Ctrl to drag freely); a one-sided angle's arrow dragged back past the sketch turns the
  revolve the other way. A thin wall's arrow drags its thickness, and dragged back through the
  curves switches the wall between Inside and Outside. Type a value with the pointer on an arrow to set it exactly.
- **Up to next** turns until the whole profile meets the body the revolve changes (Add, Remove or
  Intersect), stopping on whatever face it meets first, flat or curved. A revolve that adds and
  starts inside the body, or cuts and first enters it, is refused, as is one where part of the
  profile turns past the body without meeting it.
- **Up to face** turns until the profile reaches a face or plane, forward or reversed. A face or
  plane that contains the axis ends the turn on it; any other face, flat or curved, ends it where
  the profile first meets that face, and is refused when the profile meets other faces of its body
  first. A datum or principal plane must contain the axis. A plane can be picked from the list as
  well as selected or clicked.
- **Up to body** turns until the profile has passed wholly through a body you select, of any kind
  of result, or click when nothing is selected: each part of the end stops where that part of the
  profile last leaves the body, following the body's far side, flat or curved, whether the profile
  starts before the body or inside it. It works for a new body, a join, a cut or an intersection.
  A body the profile never meets as it turns, one part of the profile turns past, or one the
  profile is still inside a full turn round, is refused in words.
- **Past the face** on an Up to next, Up to face or Up to body turn is an angle: the end turns that
  far beyond where the profile meets the face or plane, or leaves the body, or short of it when
  negative. It must stay less than the turn itself.
- {command:model.reverse_direction} turns a one-sided, Up to next, Up to face or Up to body revolve
  the other way.
- **Profile**: Whole, or One side keeping only the regions on one side of the axis; Keep the other
  side of the axis swaps.
- **Start** begins at the sketch plane or another face or plane, as for [Extrude](extrude); the
  angle arrows turn from there.

## Result

**New body**, **Add**, **Remove from body** or **Intersect with body**, and for a new body
**Separate pieces** (one body, or a body of each piece that does not touch the others), as for an
extrusion, and a **Thin wall** fill for a shell of revolution. A new revolve adds to the body it reaches, else
makes a new body, as a new extrusion does.

A construction line in the sketch makes a good axis: it guides the drawing and never makes a
region.

To carry a profile along a curved path rather than about an axis, use [Sweep](sweep).
