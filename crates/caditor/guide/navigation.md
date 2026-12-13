# Moving around the view

## With the mouse

How the mouse turns the view depends on the input mode chosen in [Preferences](preferences) ›
Navigation:

- **caditor**: right-drag orbits, middle-drag pans and the wheel zooms.
- **Laptop**: two fingers orbit, Alt and two fingers pan, pinching zooms.
- **Fusion 360**, **FreeCAD**, **Blender** and **SolidWorks** copy those programs' mouse
  buttons; right-drag still orbits in each.

A right-click that does not move opens the view's [context menu](selection) instead of turning
the view. The bottom right corner of the view shows the buttons of the mode you chose. Zooming goes toward
the pointer. Orbit and zoom speeds and the zoom direction are in Preferences too; the zoom
direction also turns round the Blender and SolidWorks zoom drags. Orbiting turns about the point
under the pointer when the drag began, else the view's centre; a small ring marks that point while
the view turns and fades just after. Preferences can make zooming keep the view's centre still,
orbiting always turn about the view's centre, and either orbit direction turn the other way.

Double-click the middle button to fit the view, as {command:view.fit} does. This works in every
input mode, since none of them uses the middle button's double-click for anything else.

To look closer at one part, choose {command:view.zoom_box} from the View menu, the view's context
menu or the command palette, then drag a box around that part: when you let go the view zooms so
the box fills it, centred on the box's middle and toward the surface under it. It works the same
inside a sketch you are editing. It takes only the next drag; a click, a box too small to tell or
Esc ends it without changing the view, and Esc during the drag drops the box.
{command:view.previous} goes back to the view before the zoom.

## With the keyboard

- {command:view.orbit_left}, {command:view.orbit_up} and the other arrows orbit;
  {command:view.pan_left} and the other Shift+arrows pan. Holding a key glides the view on
  smoothly, and the orbit speed in Preferences sets how far each step turns.
- {command:view.zoom_in} and {command:view.zoom_out} zoom.
- {command:view.fit} frames the selection, the rows chosen in the tree, or everything. A row of a
  feature that changes a body, such as a fillet or a hole, frames that body.
- {command:view.isometric}, {command:view.front}, {command:view.top} and the other standard views
  turn the view smoothly to look from that side.
- {command:view.look_at_face} looks straight at what is selected: a flat face, a principal or
  datum plane or a sketch from its front, a round face along its axis and a straight edge or axis
  along it. Inside a sketch {command:view.look_at_sketch} faces its plane again. Pressed while the
  view already looks that way, either turns the view a quarter turn.

A key pressed while the view is still turning carries on from where the view is going, so
pressing {command:view.front} and then {command:view.fit} ends looking from the front.

## Going back

{command:view.previous} goes back to the view before the last change: a standard or saved view,
a fit, a zoom to a box, looking at a face or sketch, opening a sketch, or an orbit, pan or zoom
with the mouse or keys. Press it again to keep going back; caditor remembers the last 32 views
while the model is open. Finishing a sketch leaves the view facing it, so one press of
{command:view.previous} afterwards brings back the view you had before you opened the sketch.

{command:view.next} goes forward again to the view you stepped back from, one view for each press.
Changing the view yourself after going back, with a standard view, an orbit, a fit or anything else,
forgets the views ahead.

## The view cube

Click a face, edge or corner of the cube to look from there; hovering one shows its name and, for
the standard views, its keys. Drag the cube to orbit the view about its centre. It takes keyboard
focus like a button: the arrow keys then step to the neighbouring view.

While the view looks straight at a face, four small triangles around the cube turn it a quarter
turn to the neighbouring face on that side: from the front, the right triangle looks from the
right and the top one from the top. The two curved arrows beside the cube's upper corners are
always there and roll the view a quarter turn about the way you are looking, counter-clockwise on
the left and clockwise on the right. Each arrow is a command too, in the View menu under Camera
and the command palette, so you can give it keys: {command:view.turn_left},
{command:view.turn_right}, {command:view.turn_up}, {command:view.turn_down},
{command:view.roll_clockwise} and {command:view.roll_counter_clockwise}. From a view that is not
square on to a face, a turn orbits the same quarter turn about the view's centre.

Under the cube, Fit all frames everything (Fit selection when something is selected), and the
house button beside it goes to the Isometric view. Preferences › Appearance can hide the cube, its
arrows and both buttons; their commands and keys still work.

## Projection and saved views

{command:view.toggle_projection} switches between perspective and orthographic. Choose
{command:view.automatic_projection} to stay in perspective but turn orthographic in a standard
view.

{command:view.save} keeps the current view in the model under a name; {command:view.saved_views}
shows, renames, replaces or deletes them. {command:view.set_home} redefines what the Isometric view
shows for this model.

See also [display styles and hiding](display).
