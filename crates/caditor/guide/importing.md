# Importing

{command:file.import} reads a drawing, a model or a mesh; designs in your Fusion 360 projects
come in with one click from [Home](cloud). You can also drop files onto the window,
from any file manager on Wayland, X11 or Windows: while they are over it, a card says what dropping
them will do.

## Drawings: DXF and SVG

A drawing becomes sketch geometry: in the sketch being edited, else in a new sketch named after the
file, which is opened for editing unless a feature, a pick or another sketch is open when the
drawing arrives: that stays as it is and the notice says where the new sketch is. Before it is added, a dialog asks the unit to read it in (as the file says, by default), a
scale, whether to centre it on the origin, the plane for a new sketch and, for a drawing of several
layers, which layers to take. It shows the size the drawing will have. The centring and the plane
start as the last import left them, also after caditor is closed. The unit and scale start from the
file when it names its unit (a DXF with a known `$INSUNITS`, an SVG sized in mm, cm, in, pt or pc
with a viewBox). A file that names none starts from the unit and scale you confirmed for the last
such file, and the dialog says so; choose As the file says with a scale of 1 to read it as
millimetres again. Dashed lines come in as
construction geometry. A DXF spline given only by the points it passes through comes in as a
[fit-point spline](spline) through those points, open or closed as the file says, so you can drag
and constrain them.

Text in an SVG drawing comes in as the outlines of its letters, closed so they can be extruded,
with the holes of letters such as o, e and a left open. Its size, weight, spacing, alignment and
the place of each letter follow the drawing, but every font is drawn in Inter, the font caditor
uses, so letters from another font differ in shape and width; the report names the fonts
replaced. Italic text is set in Inter's italic; text set along a path follows it, each letter
turned to the path (or, with method stretch, bent along it, and with spacing auto set so
neighbours touch round a curve), and a stretched text length, raised or lowered letters
(superscripts and subscripts, which take Inter's own offsets) come in as drawn. Letters running past the end of their path and characters Inter
lacks are left out, each said in the report. Text in a DXF drawing is left out.

{command:sketch.toggle_first_dimension_scales} then sizes an outline traced from a picture with one
dimension; see [dimensions](dimensions).

## Models and meshes

STEP files (`.step`, `.stp`, also compressed) come in as one body per part, with their colours,
see-through bodies and faces (a Fusion appearance named clear, glass or translucent, such as
Acrylic (Clear), comes in see-through), their finishes (an appearance named for its metal or
sheen, such as Steel - Satin, Aluminum - Anodized or Plastic - Matte, comes in with the matching
[finish](bodies)), and layers; a copy coloured on its own in an assembly keeps its own
colour, and a body whose faces differ takes the colour most of them share, the others keeping
theirs. STL, OBJ and 3MF meshes come in as bodies whose flat areas are joined into flat faces.
Round areas (a drilled hole, a boss, a rod, a rounded end) and tapered ones (a countersink, a
chamfer round a hole or a boss, a tapered pin) come back as true cylinders and cones wherever the
facets lie on one within a tolerance taken from the mesh itself (a thousandth of its typical edge
length, at most 0.05 mm) and meet flat faces square to or along it, or all the way round another
such face about the same axis (a countersink above its hole), so a hole's rim takes a fillet and
the hole its axis. On turned shapes, fillets rounding the edge between a boss and its plate or
across a boss's top edge come back as true tori, and ball ends, domes and whole balls as true
spheres, closing at a point on the axis where they end in one. Rounds that stop short of a full
turn come back too: on a box with every edge filleted, each edge's fillet is a cylinder and each
corner where three fillets meet a part of a sphere, and on a plate with rounded corners, a fillet
or chamfer along its top edges is a quarter of a torus or a cone round each corner, each meeting
the faces beside it on circles and straight or arced edges along it. The report says how many of
each kind and within what. Other curved areas, round strips spanning less than a sixth of a
turn, pointed tips and round faces cut by a slanted face keep their facets. 3MF files state their unit;
STL and OBJ files carry none, so they are read as millimetres unless the size is implausible for
that (a part 0.05 across, say, is far more likely to be in metres than a twentieth of a
millimetre, and one tens of thousands across more likely in micrometres). Then a dialog asks
before the body is added: it says what was guessed, offers micrometres, millimetres, centimetres
and metres with the guess chosen, shows the size the part will have, and Import reads it in the
unit you picked. The report always says which unit was used; a part that still comes out the
wrong size can be fixed with {command:model.scale}. 3MF projects that keep each object's mesh in a part of its
own, as Bambu Studio and OrcaSlicer save them, come in whole; one naming a part the file does not
hold is refused, naming that part. Each body is an [imported body](imported-bodies) in the
tree.

## The report

Anything worth knowing (the unit used, objects left out, curves fitted, edges repaired, styling that
could not be understood) is listed in a report when the import finishes. Faces of a STEP body that
meet only as closely as the file's stated precision are moved or bent by at most that much so the
body comes in exact, and the report says by how much; a body that cannot be made to meet comes in as
flat facets, and the report says so. An edge whose curve caditor cannot read is rebuilt where its
two faces meet, so the body still comes in exact; a face whose surface it cannot read, and the faces
along an edge it cannot rebuild, are left out, the hole closed with flat facets (around the face's
own holes, which stay open), and the report names them. A file in inches or feet is converted to
millimetres, and the report says so. An assembly placing its parts more than 10,000 times in all
brings the first 10,000 copies, and the report says so. A file whose bodies would take the model
past 10,000 features and parameters is not imported, since a model that large could not be opened
whole again; import fewer parts at a time, or split the assembly between models.

Reading runs in the background; the status bar shows how far it has got (the solids built, then
the parts stored) with Cancel, and {command:file.cancel_import} stops it. Once read, the bodies are
shown as they are ready: the first ones at once, the rest in a few batches, while the status bar
counts how many of them are shown.
