# Drawings

A drawing lays out views of the model's bodies on an ISO sheet with a frame and a title block,
ready to print or send. Drawings are part of the model: they are saved with it, kept in its
version history, recovered after a crash, and every change to one can be undone.

{command:model.drawings} opens the Drawings panel; {command:model.new_drawing} makes a drawing of
the bodies selected in the view or the feature tree, or of every shown body when none is selected,
and opens it. A model keeps up to 32 drawings, each with a name of its own.

## Sheet and views

- **Sheet** is A4 to A0 (ISO 216), **Orientation** landscape or portrait.
- **Views** are front (looking along +Y), top, right, left and isometric. The front, top, right
  and left views line up with each other as **Projection** says: in first angle, used in most of
  Europe, the top view stands below the front view and the right view to its left; in third angle,
  used in North America, the other way round. The isometric view stands top right.
- **Scale** fits the sheet by default: the largest ISO 5455 scale (2:1, 1:2, 1:5, 1:10 and so on)
  at which the views fit. A chosen scale that is too large for the sheet says so; choose a smaller
  scale or a larger sheet.
- **Hidden lines** draws the edges behind the bodies dashed. Edges between faces that meet
  smoothly are left out.
- **Bodies**: every shown body, or those chosen with **Use the selected bodies**. A chosen body that
  is deleted later is named in the panel; the rest are still drawn. Bodies that overlap without
  being combined are drawn with a line where their faces cross, seen or hidden like an edge; it is
  not an edge of either body, so it cannot be dimensioned or given a centre mark.

## Section views

A section view shows the bodies cut along a plane, as if the part in front of the plane were
taken away. **Add a section view** in the panel adds one, lettered A, B, C and so on (I, O and Q
are left out, as ISO 128 advises); a drawing holds up to 23.

- **Cut on** is the front, top, right or left view the cutting plane is seen on as a line.
- **Plane** is the plane the cut runs along: the two principal planes that the chosen view sees
  as a line (on the front view, YZ across X and XY across Z), and **Datum plane** when the model
  has a datum plane that view sees as a line, at any angle. Choosing it cuts along the first such
  datum plane, exactly through it, and **Datum** picks another.
- **Cut along** appears once a face is selected in the 3D view: **Through the selected face**
  cuts along the plane of that flat face (a step, the inside of a slot, a slanted face the view
  sees as a line), flush with it, keeping what lies behind the face. With several faces, a curved
  face or one the view sees face on selected, the button is unavailable and its tip says why. The
  plane then reads **Face**, **Cut along** names the body, and **Use the selected face** moves the
  cut to another selected face, keeping its distance.
- **Through** cuts through the middle of the drawn bodies (parallel to the datum plane or face,
  for one), or at an **Offset**: the plane's **Distance** from the origin along its axis, or from
  the datum plane or face along its normal (outward from the face, so a negative distance cuts
  inside the part), which takes units and parameters like any value. The expression is
  kept, so the plane follows a parameter edited later; a distance that cannot be worked out (a
  parameter that fails, a division by zero) is named in the panel and the section is left undrawn
  until it can.
- **Look the other way** keeps the bodies on the other side of the plane and looks at them from
  this side.
- **Half section** cuts only one half of a symmetrical part and shows the other half as seen
  (ISO 128-50), with no hidden lines in either half: the cut stops at a symmetry line drawn as a
  thin chain line across the section view. **Symmetry line** runs it up the view (**Vertical**)
  or across it (**Horizontal**), **Cut half** picks which side is cut (right or left, upper or
  lower), and **Line through** puts it through the middle of the drawn bodies or at an
  **Offset**, its distance **Line at** across (or up) the view from the view's origin, which takes
  units and parameters. A turned part centred on its axis needs nothing more than ticking the box.
- **Stepped**, beside the section's name, cuts along several parallel planes joined by steps
  square to them (ISO 128-44), so one section shows features that do not lie in one plane, such
  as holes at different depths. Each **Step** says where the cut steps, **Step at**, its distance
  across (or up) the section view from the view's origin, and the plane it carries on along
  beyond it, **Plane at**, measured like **Distance**; the plane before the first step is the
  section's own. **Add a step** steps once more beyond the last (up to 8 steps), the delete
  button beside a step removes it, and removing the last makes the section full again. Steps must
  each lie at least 0.01 mm past the one before; a step out of order is refused and the panel
  says why.
- **Aligned**, beside the section's name, cuts along two planes meeting at an axis and turns the
  second into the first before drawing it (ISO 128-44), so a feature lying at an angle, such as a
  bolt hole of a flange, is shown at its true distance from the axis. The axis is a line the view
  the section is cut on sees end-on, lying on the section's plane: **Axis through** puts it
  through the middle of the drawn bodies or at an **Offset**, its distance **Axis at** across (or
  up) the section view from the view's origin. The section's own plane is cut on one side of the
  axis; the **Second plane** leaves the axis on the other side (right or left, upper or lower, as
  the section view sees it), **Turns** away from you, toward the side the section looks at, or
  toward you, by its **Angle** from the straight continuation of the first plane, more than 0° and
  less than 180°. The angle takes units and parameters; an angle outside that range is refused,
  and one a parameter puts outside it leaves the section undrawn with the reason in the panel.
- A section is only one of half, stepped and aligned: the other boxes are unavailable while one is
  ticked, and their tips say so.

The cutting plane is drawn on its view as a thin chain line with thick ends, with arrows pointing
the way the section is seen and its letter at each arrow (ISO 128-44). The section view stands
right of the other views, labelled **A–A**; the faces the plane cuts are hatched with thin lines
at 45°, 2.5 mm apart on the sheet whatever the scale, and each cut body takes the other direction
from the one before it, so neighbouring parts read apart (ISO 128-50). The bodies behind the plane
are drawn as in the other views, but without hidden lines, which sections leave out. A plane that
crosses none of the bodies says so in the panel. When the view a section is cut on is not on the
sheet, the panel says its cutting line is not drawn. On a half section whose symmetry line the
view it is cut on sees as a line (a horizontal symmetry line on the front view of a section along
YZ, for one), the cutting line runs only from the cut side to the symmetry line, where a thick
stroke shows it turning along it (ISO 128-44), with a single arrow and letter at its outer end;
otherwise it runs across the whole view as for a full section. A stepped section's cutting line
follows each plane and turns square at each step, thick at its ends and at every change of
direction and a thin chain line between. Its section view is drawn as if the planes were one:
the hatched faces of each plane stand side by side and no line marks where the cut steps. An
aligned section's cutting line runs along the first plane to the axis and bends there along the
second, thick at its ends and on both sides of the bend, its arrows each pointing the way its
plane is seen. Its section view shows what the second plane cuts turned onto the first, as seen
after turning, both cut faces hatched alike and no line where the planes meet.

A section along a datum plane follows the datum: move it, or change what it is placed by, and
the cut moves with it. When the datum plane is deleted, fails, or is turned so that the view the
section is cut on no longer sees it as a line, that section alone is left undrawn and the panel
says why; the other views are drawn as before, and undoing the deletion brings the section back.
Its view is seen square to the datum plane, with up as near the model's Z as the plane allows.

A section through a face follows that face the same way: edit the model and the cut moves with
the face. When the face is gone, its body deleted or not built, or the face turned so the view the
section is cut on no longer sees it as a line, that section alone is left undrawn and the panel
says why and what to do. It is seen square to the face, looking into the part. A cut flush with
a face of the part hatches only the material it cuts, not the face it lies on; a cut flush with
an outer face passes through none of the part, so give it a negative distance.

## Detail views

A detail view enlarges a part of another view. **Add a detail view** in the panel adds one, with a
circle on the lower left corner of the first view; it takes the next letter, shared with the
section views (A, B, C and so on without I, O and Q), so a drawing holds up to 23 section and
detail views together.

- **Enlarges** is the view the circle is on: one of the views the drawing shows, or a section view.
- **Centre across**, **Centre up** and **Radius** place the circle in the view's own model
  lengths, so it stays on the same part of the model when the sheet scale changes. They take units
  and parameters like any value; the value is kept as a length. The circle can also be dragged on
  the sheet: drag inside it to move it, or its rim to make it larger or smaller.
- **Scale** is twice the scale of the sheet by default (the nearest ISO 5455 ratio at least that
  large, for example 2:1 on a sheet at 1:1), or any ISO 5455 ratio.

The circle is drawn on its view as a thin line with the letter beside it. The detail view stands
in the column right of the other views (until it is placed by hand), under the label **B (2:1)**: the letter and its scale. It
shows the lines of the view inside the circle, clipped exactly to it, and the circle round them;
the hatching of a section carries on inside it. A detail of a view that is not on the sheet, or
that could not be drawn, says so in the panel. Deleting a section view also deletes the details of
it, and the dimensions, centre marks and callouts placed on them; a note pointing into them keeps
its text without the leader. Undo brings it all back together.

The title block takes the title, part number, revision, author and organisation from
[model properties](templates) (the title falls back to the model's file name), and shows the scale,
sheet size, projection with its ISO symbol, the units (mm) and the drawing's name. Once the drawing
has a revision table (below), its Revision cell shows the newest revision's mark instead.

## Auxiliary views

An auxiliary view looks straight at a flat face that slopes in the standard views, such as the
slope of a wedge, so the face shows at its true size and shape (ISO 128-30). Select the face in
the 3D view, then **Add an auxiliary view of the selected face** under **Auxiliary views** in the
panel; with no face, several faces or a curved face selected, the button says what to select. The
view takes the next letter, shared with the section and detail views, so a drawing holds up to 23
of them together.

The view is projected from the front, top, right or left view that sees the face as a line,
preferring one the drawing shows; a face that no principal view sees as a line, one sloping both
ways, is refused with the reason. It looks along the face's normal and is turned so that it reads
as if folded out of that view, and it stands in projection from it, on the side the **Projection**
puts it, at the sheet's scale. There it needs no label. Moved off that line (by hand, or into the
column right of the other views when there is no room beside its view), it is lettered **A** above
it, with an arrow and the same letter on the view it is projected from, pointing the way it
looks. When that view is not on the sheet, the panel says no arrow shows where it looks from.

The view follows the face: lengthen the part or change the slope, and it is drawn again. When the
face or its body is gone, or the face is turned so that its view no longer sees it as a line, that
view alone is left undrawn and the panel says why and what to do; undoing the change brings it
back. **Delete auxiliary view A** removes it with what was placed on it. An auxiliary view can be
cropped and dimensioned like the front view, and is exported with its letter and arrow.

Tick **Partial** beside the view's name to show only the face it looks square to, with the holes
through it and anything standing on it, and leave the rest of the part out (ISO 128-30). Where the
part goes on past the face, the view is broken off along the face's edge by a thin line with a
zigzag in its middle, run on a little past the outline; edges that are the part's outline in that
view stay ordinary visible lines. Untick it to draw the whole view again; either change can be
undone. A partial view needs the face's body among the drawn ones, and a dimension on an edge where the view breaks off is shown lost until the view is whole
again. Exports write the break lines thin on a layer of their own, **Break lines**.

## Placing views by hand

Each view stands where the drawing lays it out until it is dragged on the sheet, in the panel's
preview or in the sheet view. Dropping a view places it there, and each drop can be undone.
Pressing Escape before letting go puts back whatever is being dragged.

- The top, right and left views stay lined up with the front view: the top view moves only up and
  down, the right and left views only across. Dragging the front view carries them with it.
- The isometric, section and detail views move freely, their labels and circles with them.
- An auxiliary view moves freely too, and snaps back onto the line of projection from its view
  when dropped within 3 mm of it; moving that view carries an auxiliary view placed by hand with
  it.
- A view placed by hand keeps its place when the scale changes, growing or shrinking about its
  middle, and when other views are added or removed. Its place is kept from the middle of the
  sheet, so a larger or smaller sheet keeps the views together; a view that would fall off a
  smaller sheet is held at its edge.
- **Layout** in the panel lists the views placed by hand, each with a button putting it back where
  the drawing lays it out. Right-clicking a view on the sheet offers the same as **Reset
  position**.

Without dragging, click a view to pick it, drawn with a solid outline: the arrow buttons above the
sheet move it 10 mm on the sheet, and with the sheet focused (Tab) the arrow keys move it 1 mm,
10 mm with Shift. Escape lets it go; with no view picked, the arrow keys move the sheet.

## Cropped views

A front, top, right, left, isometric, section or auxiliary view can be cropped to a rectangle,
keeping only what lies inside it, to show the part of a long or busy view that matters. **Cropped
views** in the panel, under **Layout**, crops a view chosen from **Crop**, or
{command:model.drawing_crop} crops the view picked on the sheet; either takes the lower left three quarters of the view each way,
where its lines meet, ready to be adjusted. A detail view is already bounded by its circle, so it
is not cropped; crop the view it enlarges instead.

- **Left side**, **Right side**, **Bottom side** and **Top side** place the rectangle in the view's
  own model lengths, like a detail's circle, so it keeps to the same part of the model when the
  sheet scale changes. They take units and parameters like any value; the value is kept as a
  length.
- **Remove the crop of the … view** (or {command:model.drawing_uncrop} for the picked view) draws
  it whole again. Each change can be undone.

The crop can also be dragged on the sheet. Click a cropped view to pick it: its rectangle shows
dashed, with a square handle on each corner and on each side long enough to hold one. Drag a side's
handle to move that side, or a corner's to move both its sides; the view's lines are cut to the
new rectangle as you drag, and the view stays where it is until you let go, when it takes the size
of what it keeps. Nothing snaps. The sides cannot come closer than 0.01 mm, nor run past the
largest model size: the rectangle stops there and a note beside the pointer says so, as does a
notice after the drop. Each drag is one change that can be undone, and Escape before
letting go puts the crop back. The side fields above remain the way to set a crop from the
keyboard or to an exact length.

Lines crossing the rectangle stop exactly on its sides, curves included, and a section's hatching
stops on them too; no border is drawn round the view. The view takes the size of what it keeps,
so it moves closer to its neighbours, and a top or side view stays lined up with the front view.
A detail of a cropped view still enlarges the whole view. Dimensions keep measuring the whole
edge, so an edge cut by the crop still shows its full length. An annotation on an edge the crop
leaves out entirely is lost, as when the edge is gone from the model: a dimension or a hole
callout shows `?`, a centre mark is not drawn, and a note keeps its text without its leader. They
come back when the crop is widened to take in some of the edge, or removed. A crop that keeps none
of the view's lines says so in the panel.

## Dimensions and notes

Dimensions are measured from the model, never typed: each one refers to edges of a view by the
names the model gives them, the way features do, so it follows every edit and shows the length
the model has now. They are drawn as ISO 129-1 asks: thin lines, open arrows, extension lines
starting a little off the part and running a little past the dimension line, and the value above
the line in the sheet's lettering, readable from the bottom or the right of the sheet. When a
length is too short for its arrows, they move outside its extension lines and point in, each with
a short stub of line beyond it; when it is too short for its value, the value moves outside too,
beside the arrow on the side where you placed the dimension, above the line drawn on under it. An
angle's arc too short does the same along the arc, and a circle too small for an arrow inside it
takes its arrows from outside.

Values keep clear of what is drawn around them. Where a dimension's value would fall on a line of a
view, a centre mark, a note, a callout, a view label or a dimension added before it (its value,
line, extension lines or arrows), the value slides along its line, moves to the other end of a
short one, or a radius or diameter swings its leader round the circle (staying on an arc), until it
stands clear; the dimension line stays where you placed it. A value also keeps clear of every other
dimension's arrowheads, added before it or after, since an arrowhead never moves and is never
broken; a radius or diameter swings its leader so its own arrowheads keep off every text. Where no
place is clear of everything, a value would rather cross a line than sit on another text or under
an arrowhead; when nothing does better, the value stays as placed. A value you moved with **Value along** always stays where you put it. While you
drag a dimension or a view, a value that has stepped aside stays on that side while it is still
clear, so it does not flick back and forth as you pass a neighbour.

Lines still crossing a value once every dimension has its place stop short of it, a little clear
on each side, as ISO 129-1 and ISO 128-50 ask: a dimension's line or extension lines running
through another dimension's value, a note or a callout are drawn in two pieces round it, and
section hatching stops round every value, note and callout standing on it. A dimension's own value
never breaks its own lines, and arrowheads are always drawn whole. The gaps are the same on the
sheet, in the preview and in the exported PDF, SVG and DXF.

{command:model.drawing_dimension} (or **Add a dimension** above the sheet) dimensions edges of a
front, top, right, left, section, detail or auxiliary view; the isometric view is not drawn true to size, so
nothing is measured in it. Click an edge, then a second one, then where the dimension line stands:

- The same straight edge twice measures its length; two parallel straight edges the distance
  between them; two other straight edges the angle between them, on the side you place it.
- The same circle twice measures its diameter, the same arc its radius. A circle seen at a slant,
  as an ellipse, is not measured; dimension it in a view that sees it round.
- The two outline lines of a cylinder seen from the side (a shaft, a pin or a hole drawn hidden),
  or one of them twice, measure its diameter `⌀d` across them, square to the lines at the height
  you place it, with extension lines where you place it past their ends. The value is the
  cylinder's own diameter from the model. Only a cylinder is measured this way: a cone's sloping
  outline, or an outline with an edge, is refused with the reason.
- Two other edges measure between their nearest ends, or the centres of circles and arcs:
  horizontally, vertically or straight between them, as where you place it suggests.

The value shows trailing zeros left off, in millimetres. A placed dimension stays picked: drag it
or use the arrow keys (Shift for larger steps) to move it, Delete to remove it, and Escape to let
it go. **Annotations** in the panel lists them, each with **Measures** (horizontal, vertical or
straight; radius or diameter), **Tolerance**, **Decimals** (the most it shows), **Value along**
(how far the value stands from the middle of its line, in sheet millimetres; at 0 the value keeps
clear of others by itself), **Re-attach** and
**Delete**. A dimension stands in its view's own model lengths, so it moves with its view.

**Tolerance** says how far the made size may stray from a length, radius or diameter, written as
ISO 129-1 does:

- **Plus or minus** a deviation: `20 ±0.1`.
- **Deviations**, an upper and a lower one written small beside the value, the upper above:
  `20` with `+0.02` over `−0.01`. A deviation of nothing is written `0`.
- **Limits**, the largest and smallest size, the largest above.
- **ISO 286 fit**, a letter and a grade such as `⌀10 H7`: H for a hole from its size up; f, g, h,
  js, k, n and p for shafts from running to press fits; grades IT5 to IT11. **Show the
  deviations** writes them from ISO 286's table after the fit, and the panel says what they are
  for the size measured. The table covers sizes up to 500 mm; past it the fit is written alone.

When an edge or a cylinder a dimension measures disappears after an edit, the dimension is kept
and drawn dashed in the error colour with a question mark for its value, and the panel says what
it lost. **Re-attach** picks its edges again, keeping where it stands and its decimals; or delete
it.

{command:model.drawing_note} (or **Add a note** above the sheet) writes a note: click where it
stands, type it, click an edge if a leader should point at it, then **Place the note** (or Enter).
A note holds up to 200 characters over as many lines as you like: Shift+Enter starts a new line and
Enter places the note (or keeps the new text in the panel). Its lines stand one under the other,
centred on the note's place with the leader beside the first line, and are exported the same way
to PDF, SVG and DXF. In the panel its text can be changed, its leader removed and the note
deleted; a note whose edge is gone keeps its text and the panel says so.

## Centre marks and centrelines

A centre mark crosses a circle seen round with two thin long-dash-dot lines a little past its rim,
and a centreline runs along a cylinder seen from the side, a hole or a shaft, a little past each
end, as ISO 128 draws them. Each follows the circle or cylinder it marks, so it moves and grows
with the model.

{command:model.drawing_centre_marks} (or **Add centre marks to this view** above the sheet) marks
every circle seen round and every cylinder seen from the side in the view you picked on the sheet:
circles sharing a centre, such as both ends of a hole, take one mark, and a counterbore and its
bore one centreline. What already has a mark is left as it is, so the command can be run again
after the model gains holes. {command:model.drawing_centre_mark} (or **Add a centre mark or
centreline** above the sheet) marks one at a time: click a circle or the outline of a cylinder.

A centre mark is picked by a click and removed with Delete or in the panel; it does not move on
its own. One whose circle or cylinder is gone is no longer drawn, and the panel says so.

## Hole and thread callouts

{command:model.drawing_callout} (or **Add a callout to a hole** above the sheet) writes what a
hole or a thread is: click an edge of a hole, or of a face a thread was put on, then where the
text stands. A leader runs from the text to the edge, ending on a circle pointing at its centre.
The callout reads the feature each time it is drawn, so editing the hole changes it:

- A hole: its diameter `⌀6.6` and, for a blind hole, its depth `↧10`; a slot its width and
  overall length.
- A counterbore `⌴⌀11 ↧6.4`, each step of a stepped hole the same way, or a countersink
  `⌵⌀12 × 90°`, on a line of its own below.
- A tapped hole its thread above the drill, `M8-6H ↧12` then `⌀6.8 ↧15`; a thread its
  designation and length.

The symbols are drawn as lines, so they come out the same in every format. A callout is dragged
or moved like a note. One whose hole or edge is gone is drawn dashed in the error colour as `?`,
and the panel says what it lost.

## Baseline and ordinate dimensions

A set measures several points of one view from a common origin, as ISO 129-1 lays them out:

- {command:model.drawing_baseline} (or **Add baseline dimensions** above the sheet) gives each
  point an ordinary dimension from the origin, the shortest nearest the part and each longer one
  7 mm further out, so no extension line crosses a value.
- {command:model.drawing_ordinate} (or **Add ordinate dimensions** above the sheet) writes each
  point's coordinate from the origin, which reads `0`, along a short extension line ending on a
  common line, with no dimension lines; a point before the origin reads negative. Values that would
  stand closer than 5 mm are spread apart as little as they need, their extension lines jogged
  near the end.

Click the corner, edge end or circle to measure from (the end of an edge nearest the click, or the
centre of a circle or arc), then each point to measure in the same view; Escape takes back the
last click. Then click where the set stands, or press Enter (or **Place the set**) to put it
beside what it measures. It measures across when it stands above or below its points and up when
it stands beside them; **Measures** in the panel turns it.

The set is one annotation: a click on any of its values picks it, a drag or the arrow keys move it,
Delete removes it, and each is one step to undo. In the panel **Add points to …** picks more points
for it (Enter or **Add the points** adds them), each point is listed with its value and a button to
remove it, and **Decimals** sets how many decimals its values show. Each point follows its edge
through edits; one whose edge is gone shows `?` dashed in the error colour and the panel says
which, while the rest of the set stands. A set whose origin is gone is lost as a whole. Baseline
sets are exported as DXF dimensions, ordinate sets as their lines and values.

## Revision table

The panel's **Revisions** section keeps the drawing's revision table. **Add a revision** opens a
new row marked after the newest one (A, then B, and so on; 1, then 2 when you number them) and
dated today; type what changed in **Description**, who approved it in **Approved by**, change the
**Revision** or **Date** if you like (both are plain text), and press Enter or **Add the
revision**. Escape leaves the drawing as it was. Each revision is listed with **Change revision**
and **Delete revision** buttons, and every addition, change and deletion is one step to undo.

The table stands on the title block, as wide as it, in the ISO 7200 way: a header row (Rev.,
Description, Date, Approved) on the block and one row per revision above it, the newest on top.
Views the drawing lays out stand above it, so each revision makes their space a row shorter;
views and notes you placed by hand stay exactly where you put them, even over the table, until
you move them. A drawing keeps at most 20 revisions. Text too long for its cell is drawn smaller, then cut with
an ellipsis, as in the title block. The table is part of the sheet, so every export writes it.

## The sheet in the view

{command:view.drawing_sheet} (also **Show the sheet in the view** under the panel's preview, and
in the View menu) shows the open drawing's sheet across the whole view instead of the model, with
the Drawings panel beside it, so the views are larger to arrange and every setting stays at hand.
**Back to the 3D view**, the same command again or Escape (once no view is picked) shows the
model again. Editing a sketch shows the model too.

## Working out the views

Views are worked out in the background while the panel is open and again whenever the model
changes; the panel shows how many are done and the rest of caditor stays usable. A view that
cannot be drawn says why in the panel, and the other views are drawn as usual.

The sheet below the settings is a preview: drag the paper to move it, pinch or hold Ctrl and scroll
to zoom about the pointer, or use **Zoom in**, **Zoom out** and **Fit the sheet**; the percentage
beside them is how large the sheet is drawn. With the sheet focused (Tab) and no view picked, the
arrow keys move it. The sheet view works the same way.

## Exporting

{command:file.export_drawing_sheet} (or **Export…** in the panel) writes the sheet at its real
size in millimetres, with every view where the sheet shows it, as:

- **PDF**, to print at 100% or send.
- **SVG**, for documents and the web.
- **DXF**, for other CAD programs, with the outlines on layer `Visible`, hidden lines on a dashed
  layer `Hidden`, section hatching on `Hatching`, cutting lines on a dash-dot layer `Cutting`,
  centre marks, centrelines and the symmetry line of a half section on a dash-dot layer
  `Centre lines`, dimensions (as DXF dimensions,
  their tolerance part of the text, a diameter across a cylinder's outline as a linear one),
  baseline sets (as DXF dimensions), ordinate sets (as lines and values), notes and callouts on
  `Annotations` and the frame, title block and revision table on `Frame`.

The file dialog proposes the format the last sheet was written in, PDF at first; type another of
the three extensions to change it.

Lines, circles, arcs and ellipses stay exact; other curves are written as short straight pieces,
and the notice says how many. A dimension, a point of a set, a centre mark or a callout that lost
what it refers to is left out of the file, and a note whose edge is gone is written without its
leader; the notice says how many. A view that could not be drawn is left out of the file as well,
and the notice is a warning naming it, so a sheet is never taken for complete when it is not;
correct the view in the panel and export again.
