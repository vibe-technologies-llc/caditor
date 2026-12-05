# Spline

{command:sketch.spline} draws a smooth curve. It has four ways of drawing; press the tool's key
again to go to the next, or choose one from the Curve button's menu:

- {command:sketch.spline.fit}: the curve passes through every point you click, travelling
  between them in step with how far apart they are, so points bunched close together and far
  apart do not make it loop or overshoot. This is the way the tool starts in.
- {command:sketch.spline.control}: the curve follows the points you click without passing through
  the ones in the middle.
- {command:sketch.spline.closed_fit} and {command:sketch.spline.closed_control}: the same, closed
  smoothly back to the first point, so the spline bounds a region that extrudes.

Press Enter, or click the last point again, to finish; clicking the first point closes an open
spline. Enter or a click on the last point with too few points placed keeps them and says how many the spline still needs. The length and angle of the leg from the last point show as you draw, and each point can be
levelled with the one before, like a line.

## Shaping a spline

Drag its points with Select. Constrain and dimension them like any points, and use **Tangent** or
**Curvature** to make a spline run on smoothly from the curve at its end; see
[constraints](constraints). A [Blend curve](blend-curve) joins two curves with a spline that does
this for you.

A point held on a closed spline slides all the way round it, past where the spline started.

## Tangent handles

{command:sketch.add_tangent_handle} gives a fit point of a spline drawn through fit points, open or
closed, a handle: a construction line from the point along the curve. The curve leaves the point in the
handle's direction, and the handle's length is how strongly it pulls: a longer handle carries the
direction further before the curve turns away. Select the fit point (with the spline too when the
point is shared by another curve) and run the command from the Modify menu, the right-click menu or
the palette. The handle starts along the curve as it was, so adding it changes the shape very
little.

Drag the handle's free end to turn and stretch it, or constrain it like any line: make it
**Horizontal** or **Vertical**, give it an **Angle** to another line or a length to fix the pull,
make it **Parallel** to an edge, all of which the curve then follows. The handle is shown with a
tangent mark; select that mark and use Disable to let the curve go back to passing the point
freely, or delete the handle line to remove it. A point takes one handle; the spline's two ends
take them too, which sets the direction the spline starts or finishes in. On a closed spline every
point takes one, and the curve stays smooth all the way round. Undo takes a handle away.

Mirroring or patterning a spline together with its handles gives the copies handles of their own,
so they keep the same shape. Trimming, splitting or breaking a spline turns a handle on a fit point still on a kept piece into a
tangent between the handle line and that piece, a closed spline opened by trimming included.
Splines drawn by control points and conics take no handles.

## Adding control points

{command:sketch.insert_spline_point} gives a spline drawn from control points one more control
point without changing its shape. Select the spline, and a point if you want the new control point
near a place along it; with no point, it goes into the spline's longest stretch. Several splines
selected together each get one, and the command is also in the right-click menu on a spline. Add
points one at a time to refine a stretch as far as you like; Undo takes the point away.

To keep the curve exactly, the two control points beside the new one move a little along the
control polygon. If either has a constraint or another curve on it, the command stops and names it,
or, when you gave no place, picks a stretch that leaves them alone. Closed splines take points the
same way, all the way round. A spline of two control points is straight, and its new point lies on
that line where you asked; a spline of three becomes one of four on exactly the same curve, its
middle point moving towards one end and the new point appearing towards the other.

Splines through fit points and conics cannot take a point without changing shape, and the command
says which. Taking a control point away while keeping the shape is not possible exactly.

## Choosing the degree

A spline drawn from control points is cubic by default: each stretch of the curve is shaped by
four neighbouring points. You can choose another degree before you start or while drawing:
{command:sketch.more_degree} and {command:sketch.fewer_degree} (Drawing aids menu and palette)
raise and lower it, or type it in the point field, such as `5 degree`. The prompt names the degree
the spline will have, and how many points it still needs. A spline that gets fewer points than its
degree needs takes the highest degree they carry, so five points drawn at degree 8 give a degree
four spline; the choice is kept for the next spline. Both control-point ways have a degree to
choose, the open one and the closed one, and a spline closed by clicking its first point keeps the
degree chosen. A closed spline of a degree above three needs one more point than its degree, and
with fewer, such as four points at degree 5, takes the highest degree they carry. After drawing,
{command:sketch.raise_spline_degree} and {command:sketch.lower_spline_degree} (Modify menu and
palette) change the degree of the selected splines by one, keeping their control points: a higher
degree lets each point shape a longer stretch and smooths the curve more, a degree of one gives
straight segments between the points, so a closed spline of degree one is a polygon. The curve
changes shape, since the points stay where they are, and constraints on it hold as they did. An
open spline needs at least one more point than its degree and a closed one at least three (and one
more than its degree above three), up to degree 25; splines through fit points and conics have no
degree to choose and the command says so. An assistant over [MCP](mcp) draws a spline of any degree,
open or closed, or sets one with `spline_degree`. Trimming, extending, adding control points and
extruding keep the degree, and trimming a closed spline opens it into a spline of the same degree.
A distance from a spline of degree one to a point, line or circle measures from its nearest corner,
and solving moves that corner to the distance rather than turning a side to face what it is
measured from. A tangent between a spline of degree one and a line lays one of its sides along the
line (of the two sides at its corner nearest the line, the one closer to its direction) and so
takes two degrees of freedom; a tangent to a circle touches a side.

A spline drawn by control points shows its control polygon dashed while its sketch is edited;
{command:view.toggle_control_polygons} hides or shows it. A spline through fit points shows none,
since the fit points are its handles.

Splines cut other curves and can be trimmed, extended, split and broken themselves, keeping their
shape; see [Trim and extend](trim-and-extend) and
[splitting and breaking](sketch-editing). For a curve shaped by a single value, see
[Conic](conic).
