# Measure

{command:view.measure} opens the Measure panel. Measuring never changes the model, unless you
make a reading a parameter or keep it, below.

## One or two items

Select a vertex, edge, face, sketch point or curve, datum or axis to read it: a point's position, an
edge's length, a face's area and perimeter (around its outer edge), a circle's radius and centre,
an arc's sweep, a plane's normal. Select two items for a
**Between them** card with the distance, the offsets along each axis and the angle where it applies;
the closest points are joined by a line in the view. When each of the two has a natural point (a
vertex or point, the centre of a circle or arc, the centre of a sphere), the card also reads the
**Midpoint** between those points, and the view marks it with a hollow ring while the two stay
selected, Measure open or not; a [datum point](datums) made from the same selection keeps it, and
between two corners or round edges of bodies it is also a snap while sketching and a place for a
[hole](hole). With
two items selected the status bar shows the distance, and the angle where there is one, even while
Measure is closed.

Selected regions of a sketch read their area, perimeter, centroid and second moments of area, the
numbers a beam calculation needs. A region has no distance or angle to another item, so selected
with one it reads alone and a note says so. An item that is no longer in the model, or a centre of
mass whose body has no mass properties yet, says so on its card.

While the model recomputes after an edit the readings and mass cards are dimmed and their menus are
off, since they still show the model as it was.

## Mass properties

Under the readings, each body's volume, area, centre of mass and, once it has a density, its mass
and moments of inertia. They are for the bodies of the selection, else those chosen in the tree,
else every shown body, with a total for several. Set a density with
[Body colour and material](bodies). {command:view.toggle_centres_of_mass} marks each centre in the
view, so it can be measured to. Mass properties are worked out exactly from each body's faces the
first time something asks for them, in the background; until then a body's card says so, and on a
large assembly the total follows a few seconds later. While they are worked out the section counts
the bodies done, and **Cancel** stops the rest: their cards say they were stopped, and **Work them
out** starts them again. A mass reads in micrograms, milligrams, grams or kilograms, whichever fits,
to four significant digits, following the Numbers preference. A body not yet prepared for display
has no mass properties to work out: its card says whether it is waiting, was stopped (**Show the
rest** in the status bar prepares it) or could not be drawn, and a note says why the total of
several bodies is missing. {command:view.cancel_mass_properties} and
{command:view.work_out_mass_properties} do the same from the search and the View menu's Background
work.

## Relative to

Once the model has a [coordinate system](coordinate-systems), **Relative to** reads positions and
directions along its axes instead of the world's, a body's centre of mass among them. Moments of
inertia stay along the model's axes.

Values marked ≈ are approximate, with a note saying why. **Copy all** puts every reading on the
clipboard as text, the all-bodies card included, and says how many cards it copied.

Each reading has a menu, on its "⋯" button or a right-click: **Copy value** copies that reading as
shown, with its unit, and for a length, angle, area, volume or mass **New parameter from this
value** adds a [parameter](parameters) holding it in the model's unit (a mass as a plain number of
grams), named after the reading (`distance1`), and puts the cursor in its name to rename it. It is
one change Undo takes back.

## Keeping a measurement

For a distance, an angle or an offset along X, Y or Z between two items, or the length, radius,
sweep, area or perimeter of one, the row's menu also has **Keep this measurement**. A point's
position offers **Keep this measurement along X**, **Y** and **Z**, keeping one coordinate. A
body's mass card offers it for the volume, the surface area, the mass (once the body has a
density) and, along X, Y or Z, the centre of mass; so does the position of a centre of mass marked
in the view. It adds a
Measurement to the feature tree that takes the reading again every time the model is recomputed,
and a parameter named after it (`distance1`) that holds what it reads; the cursor goes to the
parameter's name to rename it, say to `clearance`. The reading is drawn in the view with its value
(the closest points joined by a line), so a clearance can be watched while upstream features
change. Hide it from its row like a datum. An offset or a position kept while **Relative to**
names a coordinate system is measured along that system's axis, a position from its origin.

A kept volume, mass or centre of mass is worked out exactly from the body's faces as the model is
recomputed, only while a measurement asks for it and only again when the body changes, so
changing the density alone updates the mass at once. A kept mass is a plain number of grams, and
fails, saying so, while its body has no density.

Features below the measurement in the tree can use its name in their values: an extrusion of
`clearance - 1 mm` follows the gap it measures. Other parameters can use it too (`gap = clearance
/ 2`), and features below the measurement can use those. A measurement is taken where it stands in
the tree, so a feature above it cannot use it, directly or through another parameter; that is
refused naming the chain. Its parameter shows the reading and cannot be edited.

Open a measurement from its row to change it. **Reads** switches what it reads among what its items
allow: Distance, Angle or Offset along an axis for two items (a point has no angle), Length,
Radius, Sweep, Area, Perimeter, Volume, Mass or Position along an axis for one (a round edge has a
radius and a sweep, a face an area and a perimeter, a body a volume, an area, a mass and the
position of its centre of mass, a point a position). **From**, **To** or **Of** name the items;
**Use selected** takes the one selected item instead, or **Choose in the view** waits for a click;
a measurement of a body takes the body of the face, edge or corner chosen. An offset's or a
position's **Along** row picks the X, Y or Z axis, or takes any axis, straight edge, round face or
sketch line the same way; a position along such an axis is measured from the point the axis
passes through. Each change is one change Undo takes back.

What it measures is followed like any reference: faces, edges and corners keep their names across
upstream edits. When one is gone the measurement fails with the reason, and features using its
value fail with it, pointing back to it; everything else carries on. An edge whose sketch curve is
later cut in two by [Trim](trim-and-extend) or split keeps all its pieces: its length is theirs
added up, and a distance or angle is taken from the nearest piece. When a piece no longer lies
along the old edge, the measurement stops and says the edge was split, so you can measure again. The parameter's stored value
follows each reading, so deleting the measurement leaves its parameter, if something uses it, as
an ordinary parameter holding the last reading, and the features using it keep their shape.

To find bodies that overlap, see [Check interference](interference).
