# Shell

{command:model.shell} hollows a body, leaving walls of a thickness and opening the faces you
choose. Select the faces to open, then choose Shell. With only one body shown, Shell can be
chosen first: the body is hollowed closed, and each face clicked after is opened.

A [pattern](patterns) or [mirror](mirror) placed right after the shell and repeating the shell
with the features whose faces it opens opens and hollows every copy too.

While it is open, click faces in the view to open or close them; the opened faces show in the
selected colour. **Choose in the view** in the panel first opens the faces of the body selected
then. The panel lists them, each with a button to close it again (hovering one lights it in the
view); when the shell fails over an opened or own-thickness face, the failure in its row has
**Leave this face out**, which closes or resets that face in one undoable change. The panel also sets the
**Thickness**. Typing it previews the result before you press Enter. An arrow on the rim of the
first opened flat face drags the thickness, standing on the side the walls grow; dragged back
through the face it switches the walls between Inside and Outside.

A new shell starts from the thickness last used on one, kept between sessions (a thickness naming
a parameter the model lacks falls back to 1 mm).

**Walls** says where the walls go: **Inside** hollows them out within the body's faces, so its
outside stays as it was; **Outside** grows them beyond the faces, so the hollow is the body as it
was; **Both sides** puts half of each wall either side. The opened faces stay where they are, so
the walls end flush with them.

**Own thickness** gives chosen faces a wall of their own thickness, such as a thicker floor. Press
**Choose faces** and click faces in the view: each click gives a face its own thickness, starting
at the shell's, or gives it the shell's thickness again (a click made while the model is still
recomputing waits and applies once it is ready); press Escape when done. Each face then
has its own field, which takes units, expressions and parameters like the thickness, and a button
to remove it. It also has its own arrow standing on the face, pointing the way the wall grows,
that drags the face's thickness as the main arrow drags the shell's. An opened face has no wall, so
it cannot take a thickness of its own.

Flat faces open, and so do round faces (cylinders, cones, spheres and tori) on the outside of the
body that meet the faces left closed at sharp edges. Faces swept from splines or curves can be
neither opened nor offset yet.
Faces leaning over an opening, such as a chamfer around it, keep their thickness up to the
opening; when the thickness would close the opening or cut such a wall thinner, the shell names
the face and asks for a smaller thickness instead.
A face narrower than the walls it lies between, such as a small chamfer or a low side between a
chamfer and the floor, closes up and leaves the cavity, its neighbours' walls meeting where it was.
Several can close at once, so walls thicker than the chamfers around an opening may narrow the
cavity to a ridge or a point that still reaches through the opening. When two such faces lie side
by side and their neighbours cannot meet, the shell names them and asks for a smaller thickness.
Where two ridges or grooves of nearly the same height cross, their walls may pass each other
inside: the hollow then follows whichever ridge ends up higher straight through the crossing.
Three ridges crossing at one point hollow the same way, and a cross roof whose ridge ends just
past the main ridge keeps its end inside as a bump standing on the main roof. A cross roof whose
ridge stops just below the main ridge, its end poking out of the roof behind, hollows the same
way too: once the walls are thick enough for its ridge to stand higher inside, it runs on through
the main ridge.
Walls thicker than the material under a groove meet the floor's wall, so a closed shell's hollow
divides into separate chambers there.

To stiffen the walls of a shelled box, draw a line across it and add a [Rib](rib): it runs on
to the walls and down to the floor by itself.
