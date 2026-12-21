---
paths:
  - "crates/caditor-document/src/drawings.rs"
  - "crates/caditor-document/src/drawings_tests.rs"
  - "crates/caditor-document/src/drawing_views.rs"
  - "crates/caditor-document/src/drawing_sections.rs"
  - "crates/caditor-document/src/drawing_half_sections_tests.rs"
  - "crates/caditor-document/src/drawing_face_sections_tests.rs"
  - "crates/caditor-document/src/drawing_stepped_sections_tests.rs"
  - "crates/caditor-document/src/drawing_aligned_sections_tests.rs"
  - "crates/caditor-document/src/drawing_details.rs"
  - "crates/caditor-document/src/drawing_auxiliaries.rs"
  - "crates/caditor-document/src/drawing_auxiliaries_tests.rs"
  - "crates/caditor-document/src/drawing_clip.rs"
  - "crates/caditor-document/src/drawing_dimensions.rs"
  - "crates/caditor-document/src/drawing_dimensions_tests.rs"
  - "crates/caditor-document/src/drawing_centres.rs"
  - "crates/caditor-document/src/drawing_centres_tests.rs"
  - "crates/caditor-document/src/drawing_clearance.rs"
  - "crates/caditor-document/src/drawing_clearance_tests.rs"
  - "crates/caditor-document/src/drawing_callouts.rs"
  - "crates/caditor-document/src/drawing_callouts_tests.rs"
  - "crates/caditor-document/src/drawing_fits.rs"
  - "crates/caditor-document/src/drawing_fits_tests.rs"
  - "crates/caditor-document/src/drawing_sheet.rs"
  - "crates/caditor-document/src/drawing_revisions.rs"
  - "crates/caditor-document/src/drawing_revisions_tests.rs"
  - "crates/caditor-document/src/drawing_sets.rs"
  - "crates/caditor-document/src/drawing_sets_tests.rs"
  - "crates/caditor-file/src/drawings.rs"
  - "crates/caditor-file/src/tests/drawings.rs"
  - "crates/caditor-file/src/export/drawing_sheet.rs"
  - "crates/caditor-file/src/export/pdf.rs"
  - "crates/caditor/src/drawings_panel.rs"
  - "crates/caditor/src/drawing_revisions.rs"
  - "crates/caditor/src/drawing_auxiliaries.rs"
  - "crates/caditor/src/drawing_section_faces.rs"
  - "crates/caditor/src/drawing_section_steps.rs"
  - "crates/caditor/src/drawing_section_arms.rs"
  - "crates/caditor/src/drawing_sets.rs"
  - "crates/caditor/src/sheet_views.rs"
  - "crates/caditor/src/sheet_canvas.rs"
  - "crates/caditor/src/sheet_crops.rs"
  - "crates/caditor/src/sheet_export.rs"
  - "crates/caditor/src/sheet_tools.rs"
  - "crates/caditor/src/ui_tests/drawings.rs"
  - "crates/caditor/src/ui_tests/drawing_marks.rs"
  - "crates/caditor/src/ui_tests/drawing_revisions.rs"
  - "crates/caditor/src/ui_tests/drawing_auxiliaries.rs"
  - "crates/caditor/src/ui_tests/drawing_section_faces.rs"
  - "crates/caditor/src/ui_tests/drawing_section_steps.rs"
  - "crates/caditor/src/ui_tests/drawing_section_arms.rs"
  - "crates/caditor/src/ui_tests/drawing_crops.rs"
  - "crates/caditor/src/ui_tests/drawing_sets.rs"
  - "crates/caditor/guide/drawings.md"
---

# Technical drawings

A drawing lays out standard views, section views, detail views and auxiliary views of the model's
bodies, any but a detail cropped to a rectangle if wanted, on an ISO sheet with a frame and a title block, with
dimensions measured from the model (toleranced if wanted), baseline and ordinate sets, notes,
centre marks and centrelines,
hole and thread callouts and a revision table, and exports it as PDF, SVG or DXF. It is model
content, worked out from the kernel's hidden lines, never a picture of the 3D view.

## In the document (`drawings.rs`)

- `Drawings` holds the model's `Drawing`s in the user's order and `next_id`, the table's own
  counter: a `DrawingId` is never reused, `same_content` ignores the counter and a set given to
  `Edit::SetDrawings` never lowers it (`first_free_id` of the given set or the current one,
  whichever is larger). It is content in the `same_content`/`transaction_to`/`heap_size` family
  (`document.md`), ignored by recompute, with one whole-set edit whose inverse holds the previous
  set; `Touched::drawings` names it in the undo history.
- A `Drawing` is a `name` (one trimmed line via `drawing_name`, unique ignoring case, at most
  `MAX_DRAWING_NAME_CHARS`), `size` (`SheetSize`, ISO 216 A4 to A0, A3 by default), `orientation`,
  `projection` (`Projection::FirstAngle` by default, or `ThirdAngle`), `scale` (`DrawingScale::Fit`
  or a `ScaleRatio` of whole terms up to `MAX_SCALE_TERM`; `ScaleRatio::PREFERRED` are ISO 5455's
  ratios from 50:1 to 1:1000), `views` (a set of `StandardView`s), `bodies` (empty draws every shown
  body; at most `MAX_DRAWING_BODIES`), `hidden_lines`, `sections` (`SectionView`s, below) and
  `details` (`DetailView`s, below) and `auxiliaries` (`AuxiliaryView`s, below). At most `MAX_DRAWINGS` per model. `checked` (given the document)
  refuses the rest in words (`EditError::Drawing*`), and an offset naming a parameter the model
  lacks (`MissingParameter`); a body id is stored like any (its maker storable) and raises the
  feature counter like a selection set's.
- A parameter a section's offset, a step's offset or an aligned section's angle names
  (`SectionView::expressions`: the lengths of `SectionView::offsets` and the angle) is in use like
  one a feature names: `used_parameters`,
  `parameter_user_ids` (`ParameterUser::Drawing`) and `parameter_users` count it, so
  `RemoveParameter` refuses it, `inline_parameter` substitutes its expression into them in
  one `SetDrawings`, and `Document::scaled` rewrites each offset as a placed length (scaled about
  the centre, shifted along the plane's axis; a datum or face section's offsets only scale, since
  the datum or face moves with the model; an angle is left as it is), and a step's position and an
  aligned section's axis like a half section's line, in the section's frame along its step axis. A crop or detail on a datum or face section shifts with
  the model in that section's frame, which needs the evaluated normal of its reference
  (`SeenFrames::section_normals`, by drawing and letter), and a crop or dimension on an auxiliary
  view in its frame, which needs the face's: `Document::scaled_in(scale, evaluation)` (what the app
  calls) reads both, `scaled` alone leaves those unshifted.
- Builders, each one checked transaction: `adding_drawing(bodies)` ("Drawing N", returns its id),
  `changing_drawing(id, label, change)`, `deleting_drawing(id)`, `adding_section_view(id)` (returns
  its letter); the app changes and deletes a section through `changing_drawing`.
- A `SectionView` is a `letter` (one of `VIEW_LETTERS`, A to Z without I, O and Q as ISO 128
  advises, unique among the drawing's sections and details together, so at most `MAX_SECTION_VIEWS`;
  `Drawing::new_section` takes the first free one, `unused_letter`, and is the drawing's key for the
  view), its `parent` (`StandardView::SECTIONED`: front, top, right or left), a `plane`
  (`SectionPlane`: `Yz`, `Xz` or `Xy` through a point on its axis, `Datum(FeatureId)`, a datum
  plane feature of the model, or `Face(FaceAttachment)`, a flat face of a body held as an
  auxiliary view holds its face, so it follows the face through edits; `SectionPlane` is not
  `Copy`), a `place` (`SectionPlace::Centre` of the drawn bodies' box, or
  `Offset`, the plane's distance from its reference along the reference's normal: the origin
  along the axis, the datum plane's origin along its evaluated normal, or the face's plane along
  its outward normal; an `Expression` of length
  kept as typed so it follows the parameters it names), `reversed` and `extent` (`SectionExtent::Full`,
  the default, `Half(HalfSection)`, `Stepped(Vec<SectionStep>)` or `Aligned(AlignedSection)`,
  below; one enum, so a section is only ever one of them). A datum is held by id like
  a callout's feature (`Drawings::section_datums`, checked storable and raising the feature
  counter in `set_drawings`), a face's body likewise (`Drawings::section_face_bodies`), never
  refused when stored: whether it exists, is a datum plane or a flat face and is
  seen edge-on depends on the evaluation, so it is found out when the view is worked out, and a
  datum or body deleted (deletion of a feature others use is allowed, `document.md`) fails that
  section alone until the deletion is undone.
  `SectionPlace::resolve` evaluates it against `ParameterValues` when the views are worked out, to a
  `ResolvedPlace` (`Centre` or `Offset(mm)`) or a `DrawingViewError::Offset` (the evaluation error)
  or `OffsetOutOfRange` (not finite or past `MAX_SECTION_OFFSET`), so a value only a parameter can
  change is never refused when stored. A principal plane must be seen as a line in the parent
  (`SectionPlane::may_be_edge_on_in`, true of any datum or face on a sectioned view), else
  `SectionPlaneFacesParent`. A principal section looks like the standard view along the plane's
  axis (YZ as the right view, XZ as the front, XY as the top); a datum or face section looks
  against the reference's normal (into the material, for a face) with up the model's Z laid onto
  the plane (Y when the plane is level), so a datum
  plane equal to YZ or XY is seen as those are; either looks the other way when `reversed`, and
  the kept bodies are on the side it looks toward. `DrawnView` (`Standard`, `Section(letter)`,
  `Detail(letter)` or `Auxiliary(letter)`) keys every drawn view.
- A `HalfSection` (ISO 128-50) is an `axis` (`SymmetryAxis::Vertical` or `Horizontal` in the
  section view's own frame), `through` (`AxisPlace::Centre`, the drawn bodies' box centre in that
  view, or `At(mm)`, the line's coordinate across the view, x for a vertical line and y for a
  horizontal one, in the view's own model coordinates like a crop) and `cut` (`CutHalf::High`, the
  right of a vertical line or the upper side of a horizontal one, or `Low`). The symmetry line is
  this line of the view, never detected from the geometry: the user puts it on the part's axis,
  and through the centre already is for a part centred in its box. `At` is a plain number checked
  like a crop's corner (`SectionAxisOutOfRange` past `MAX_DETAIL_EXTENT` or not finite);
  `Document::scaled` scales it and shifts it by `Rescaler::view_shift` of the section's frame.
- A stepped section (ISO 128-44, a section in two or more parallel planes) is the section's plane
  and an ordered list of `SectionStep`s: `at`, where the cut steps, a coordinate across the
  section view in its own model coordinates like a crop's, and `offset`, the distance of the plane
  beyond it from the section's reference along the reference's normal, an `Expression` of length
  like `SectionPlace::Offset`; before the first step the section's own place holds. Which
  coordinate `at` is follows from the parent: `SectionView::step_axis` is the section frame's axis
  nearest the parent's trace of the plane (`parent look × normal`), as a `SymmetryAxis`
  (`Vertical`, steps across x; `Horizontal`, steps up y). Checked when stored: at least one step
  (`SectionWithoutSteps`), at most `MAX_SECTION_STEPS` (8, `SectionTooManySteps`), each `at` finite
  within `MAX_DETAIL_EXTENT` (`SectionStepOutOfRange`) and at least `MIN_STEP_SPACING` (0.01 mm)
  past the one before (`SectionStepsOutOfOrder`), and offsets naming only parameters the model has
  (`MissingParameter`); an offset is evaluated when the view is worked out, like the place, to
  `DrawingViewError::StepOffset { step }` or `StepOffsetOutOfRange { step }` (numbered from 1).
- An aligned section (ISO 128-44, a section in two intersecting planes, the second turned into the
  plane of projection) is the section's plane, whose half on one side of an axis it cuts along,
  and an `AlignedSection`: the axis is a line square to the parent's view lying in the plane,
  `through` (`AxisPlace::Centre`, the drawn bodies' box centre, or `At(mm)`, its coordinate across
  the section view along `step_axis`, like a step's `at`), `arm` (`CutHalf`, the side of the axis,
  as the section view sees it, the second plane leaves on), `turn` (`ArmTurn::Away`, the second
  plane turning toward the side the section looks at, or `Toward` the viewer) and `angle`, an
  `Expression` of angle, the turn from the straight continuation of the first plane, kept as typed
  (default `DEFAULT_ARM_ANGLE`, 45°). Checked when stored: an `At` finite within
  `MAX_DETAIL_EXTENT` (`SectionArmAxisOutOfRange`), an angle naming no parameter strictly between 0°
  and `MAX_ARM_ANGLE` (180°, `usable_arm_angle`; `SectionArmAngleOutOfRange`, also for one not an
  angle), and only parameters the model has (`MissingParameter`); one naming a parameter is
  evaluated when the view is worked out, to `DrawingViewError::ArmAngle` or
  `ArmAngleOutOfRange`.
- A `DetailView` is a `letter` (the same `VIEW_LETTERS` pool, so a letter is a section or a detail,
  never both: `ViewLetterRepeated`; at most `MAX_DETAIL_VIEWS`), its `parent` (`DetailParent`: a
  `StandardView`, drawn or not, or a section's letter, which the drawing must have:
  `DetailParentMissing`), a `centre` and `radius` in the parent view's own model coordinates
  (millimetres in the view's frame, `HiddenLineView::frame`, never sheet lengths, so a change of
  sheet scale leaves the circle on the same part; `DetailOutOfRange` past `MAX_DETAIL_EXTENT`, not
  finite or under `MIN_DETAIL_RADIUS`) and a `scale` (`DetailScale::Enlarged`, the default, is
  `ScaleRatio::enlarging` of twice the sheet scale: the smallest ISO 5455 ratio at least that,
  50:1 at most; or a chosen `ScaleRatio`, checked as the drawing's is). The values are plain
  numbers, not expressions, so a detail names no parameter. `adding_detail_view` (returns its
  letter) builds the transaction; the app changes and deletes through `changing_drawing`, deleting
  a section's details with it since a detail of a missing section is refused. `Document::scaled`
  multiplies the circle by the factor and shifts its centre by the model shift along the parent's
  view axes (`Rescaler::view_shift`).
- An `AuxiliaryView` (ISO 128-30, ISO 5456-2) is a `letter` (the same `VIEW_LETTERS` pool as
  sections and details, `ViewLetterRepeated` across all three; at most `MAX_AUXILIARY_VIEWS`,
  `DrawingTooManyAuxiliaries`), its `parent` (one of `StandardView::SECTIONED`, drawn or not, else
  `AuxiliaryParentUnusable`) and the `face` it looks square to, a `FaceAttachment` (body id and
  `FaceReference`, `kernel-naming.md`), so it follows the face through edits as a sketch on a face
  does, and `partial` (ISO 128-30's partial view: only that face, below). The body id is stored
  and counted like a callout's feature (`Drawings::auxiliary_bodies`,
  checked storable and raising the feature counter in `set_drawings`). Whether the face still
  exists, is flat and is seen edge-on depends on the evaluation, so like a datum section it is never
  refused when stored and fails alone when worked out. `adding_auxiliary_view(id, face, normal)`
  (returns its letter; "New auxiliary view") takes the outward normal the app captured with the
  face and picks the parent with `Drawing::auxiliary_parent`: the first sectioned view whose look
  is square to the normal (`tolerance::perpendicular`), preferring one the drawing shows; none is
  `AuxiliaryFaceSeenFaceOn`. The app deletes one through `changing_drawing` ("Delete auxiliary
  view", forgetting the marks on it like a detail's delete) and makes it partial or whole ("Make a
  partial auxiliary view", "Make a whole auxiliary view").
- `AuxiliaryView::look_and_up(normal)` is the classical folding-line view: it looks against the
  face's outward normal; with `u` the normal's direction on the parent's sheet (its parts along the
  parent's right and up, normalized) and `t` the in-plane direction square to it
  (`-u.y·right + u.x·up`), up is `u.y·look + u.x·t` of the parent's look, so the parent's look maps
  onto `u` on the auxiliary's sheet and an auxiliary of a level face from the front view reads as
  the top view does. Both frames share the world origin and the sheet scale, so a view projected
  along `u` from its parent lines up point for point.
- `positions` maps a `DrawnView` to where the user placed it: the centre of the view's box on the
  sheet, in sheet millimetres from the middle of the sheet's view area, at most `MAX_VIEW_PLACE`
  either way (`ViewPlaceOutOfRange` past it or not finite). A view without one is laid out
  automatically. `normalized` drops positions of views the drawing no longer has (an unticked
  standard view, a deleted section or detail), so a reused letter never inherits one. Sheet
  positions are not model lengths: `Document::scaled` leaves them alone.
- `crops` maps a standard, section or auxiliary view (`DrawnView::is_croppable`) to a `ViewCrop`, the rectangle
  (`min` and `max` corners) the view keeps, in the view's own model coordinates like a detail's
  circle, so a change of sheet scale leaves it on the same part; `Document::scaled` scales its
  corners and shifts them by `Rescaler::view_shift`. A crop on a detail is refused
  (`DetailCropped`: its circle already bounds it), and one with a corner not finite or past
  `MAX_DETAIL_EXTENT`, or narrower or shorter than `MIN_CROP_SIZE` (min not below max) is
  `CropOutOfRange`. `normalized` drops the crops of views the drawing no longer has, as it does
  positions.
- `dimensions` (`DrawingDimension`) and `notes` (`DrawingNote`) are the drawing's annotations, each
  with an `AnnotationId` from the drawing's own counter `next_annotation` (`new_annotation_id`,
  `first_free_annotation`), shared by both kinds, never reused: `set_drawings` keeps each drawing's
  counter at least the one it had, and `Drawing::same_content` (so `Drawings::same_content`)
  ignores it. At most `MAX_ANNOTATIONS` together; an id repeated, a dimension's `place` past
  `MAX_DETAIL_EXTENT` or not finite, its `text_offset` past `MAX_TEXT_OFFSET`, `decimals` past
  `MAX_DIMENSION_DECIMALS`, a note's text empty or past `MAX_NOTE_CHARS` (`note_text` trims each
  line, collapses its spaces and drops blank lines at either end and doubled ones inside, in
  `normalized`) or its `at` past `MAX_VIEW_PLACE` are refused in words.
- A dimension is a `view` (`DrawnView`), a `measure` (`DimensionMeasure`: `Linear` between two
  `EdgePoint`s, an edge's `EdgeSpot` `Start`, `End` or `Centre`, `Horizontal`, `Vertical` or
  `Aligned` (`DimensionDirection`); `Parallel` between two straight edges; `Radius` or `Diameter`
  of a round edge; `Angle` between two straight edges; `CylinderDiameter` across the outline of a
  cylinder seen from the side, by its `FaceName`), a `place` in the view's own model
  coordinates (like a detail's circle, so it stays by the part when the view moves, and
  `Document::scaled` moves it with the part by `Rescaler::view_shift` of its view or a detail's
  parent), `decimals` (the most shown, trailing zeros dropped) and `text_offset` (sheet millimetres
  along its line). Edges are referred to by `EdgeName` alone and a cylinder by `FaceName` alone,
  never by position, so a dimension follows edits as features do. A dimension whose view is gone is
  kept, not dropped: it shows as lost. A note is `text` (lines joined by `\n`), `at` (sheet
  millimetres from the view area's middle, like a position) and an optional `NoteLeader` (a view
  and an `EdgeName`).
- A dimension's optional `tolerance` (`DimensionTolerance`): `Symmetric` (±, above zero),
  `Deviations` or `Limits` (an upper and a lower deviation, upper above lower), or `Fit` (an
  `IsoFit` and whether its deviations are written). Deviations are plain millimetres (degrees on an
  angle) of at most `MAX_DEVIATION` either way, not expressions and not scaled by
  `Document::scaled`, since a tolerance is a manufacturing limit, not model geometry. A fit on an
  angle is refused (`FitOnAngle`); `is_usable_on` is the same check for the file reader.
- `centres` (`CentreMark`) and `callouts` (`DrawingCallout`) share the annotation counter and
  `MAX_ANNOTATIONS` (`annotation_count`). A centre mark is a view and a `CentreTarget`: `Circle`
  (an `EdgeName` seen round: a centre mark) or `Cylinder` (a `FaceName` whose silhouettes are two
  parallel lines: a centreline). It has no place of its own; it stands where its target is. A
  callout is a view, the `FeatureId` of the hole or thread it reads (stored and counted like a
  drawing's bodies in `set_drawings`), the `EdgeName` its leader points at and `at` (sheet
  millimetres like a note, `CalloutPlaceOutOfRange` past `MAX_VIEW_PLACE`).

- `dimension_sets` (`DimensionSet`, `drawing_sets.rs`) share the annotation counter and
  `MAX_ANNOTATIONS`, a set counting once. A set is a view, a `kind` (`DimensionSetKind::Baseline`
  or `Ordinate`), an `axis` (`SetAxis::Horizontal` or `Vertical` in the view's frame), an `origin`
  and its `members`, each an `EdgePoint` like a linear dimension's ends (so a set follows edits by
  `EdgeName`), a `place` in the view's own model coordinates like a dimension's (moved and scaled
  the same way, `Rescaler::view_shift`) and `decimals`. `DimensionSet::checked` refuses a set with
  no member (`DimensionSetEmpty`), more than `MAX_DIMENSION_SET_MEMBERS` (40,
  `DimensionSetTooLarge`), a point twice or a member equal to the origin
  (`DimensionSetPointRepeated`), and a place or decimals as a dimension's. Members are kept in the
  order they were picked; the layout sorts them. Deleting a section or detail forgets the sets on
  it with the other marks (`forget_marks_on`).

- `revisions` (`DrawingRevision`, `drawing_revisions.rs`) are the drawing's revision table, oldest
  first, at most `MAX_REVISIONS` (20, so the table leaves room for views on an A4 landscape sheet):
  each a `mark` (needed: `RevisionMarkEmpty`), `description`, `date` and `approved`, all free text
  the user types, the date never parsed. `RevisionField` names the four (label, table caption,
  `max_chars`: 20, 200, 40 and 60, `RevisionTooLong` past them); `normalized` makes each one line
  (`revision_text` collapses whitespace). Rows have no ids: nothing refers to a revision, and the
  table is ordered by when they were made. `new_revision(date)` takes `next_revision_mark` after
  the newest (letters count on as A, B … Z, AA, numbers keep their width, anything else is the
  count plus one), the first being A. The app adds, changes and deletes one through
  `changing_drawing` ("Add revision", "Change revision", "Delete revision").

## ISO 286 fits (`drawing_fits.rs`)

- `IsoFit` is a `FitLetter` (hole H; shafts f, g, h, js, k, n, p) and a grade in `FIT_GRADES`
  (IT5 to IT11), written and read as its code ("H7", "js6"). `deviations(size)` gives the upper
  and lower deviation in millimetres from ISO 286-1's tables, kept small and exact: the standard
  tolerance grades and the fundamental deviations of those letters over the thirteen main size
  ranges up to `MAX_FIT_SIZE` (500 mm), a size on a step belonging to the range it ends (rounded to
  a millionth first, so measuring noise keeps it there). js is ±IT/2 with odd values of IT7 to IT11
  rounded down to even, as ISO 286-2 tabulates; k is raised only for IT4 to IT7. Sizes past the
  table, or not above zero, have none. The tests hold it to published ISO 286-2 values.

## Views (`drawing_views.rs`)

- `StandardView::look_and_up`: front looks along +Y with Z up (sheet x is model X), top along -Z
  with Y up, right along -X, left along +X, isometric along (-1, 1, -1) with Z up.
- `drawing_view(view, solids)` runs kernel `hidden_lines` (`kernel-hidden-lines.md`) at
  `MeshQuality::SMOOTH`'s tolerance for the bodies' extent, under `catch_unwind`, and keeps sharp
  edges, silhouettes and crossings only: tangent edges and seams are left out, as ISO 128 draws
  them. A crossing (`ViewSource::Crossing`, two bodies overlapping without a combine) names the two
  faces, not an edge, so `pick_edge` and `centre_target_at` pass it by and nothing annotates it;
  it draws and exports like an edge, the sheet and export never reading a piece's source. It is
  interruptible (`Cancelled`); no solid is `NoBodies`. `ViewLines::bounds` sizes the view on the
  sheet. `drawn_bodies` resolves which bodies a drawing draws in an `Evaluation` (with every body
  standing that is not hidden when none are chosen) and names the chosen ones missing.
- `AuxiliaryView::resolve(document, evaluation)` (`drawing_auxiliaries.rs`) gives a
  `ResolvedAuxiliary`, the face's plane (outward normal, origin the middle of its edges' box laid
  onto the face), or `AuxiliaryBodyMissing` (not in the document), `AuxiliaryBodyNotBuilt` (no solid in
  the evaluation), `AuxiliaryFaceLost`, `AuxiliaryFaceAmbiguous` or `AuxiliaryFaceNotFlat` (the
  `FaceAttachment::resolve` failures) or `AuxiliaryFaceFacesParent` (the normal no longer square to
  the parent's look), each in words naming the body or view; the panel adds what to do
  (`drawing_auxiliaries::remedy` in the app). The resolved plane is part of the app's key for the
  view, so a face that turns or moves redoes it. `auxiliary_view(auxiliary, resolved, bodies)`
  (the drawn bodies by id, `DrawnBodies::seen` or `seen_bodies`) runs the same `lines_seen` as a
  standard view, frame from `ResolvedAuxiliary::look_and_up`, with hidden lines as the drawing
  says, drawing every drawn body; it runs under `catch_unwind`.
- A partial auxiliary view (`partial`) keeps, of those lines, only the face's (`partial_lines`):
  the face's body must be among the drawn ones and its face found on it, else
  `PartialFaceNotDrawn`. Every piece of an edge bounding the face (any loop, visible or hidden as the
  drawing says) is kept, and any other piece only when it is visible and lies within the face's
  outer outline: its loop's edges sampled at the view's tolerance (`MeshQuality::SMOOTH` of the
  drawn bodies' extent) into a segment outline in view coordinates, the piece's ends inside or on it
  and seven points between strictly inside, half a side step clear of it. So holes through the face
  and what stands on it stay, the rest of the part goes, and hidden lines behind the face (the rest
  of the part again) are left out. An edge of the outer loop is where the view breaks off when the
  part goes on past it in this view: from its middle a point a side step (four chords, at least
  `32 × LINEAR_RESOLUTION`) out of the outline is cast at along the look from in front of the
  face's body (`SolidClassifier::first_crossing`), and a crossing means the body covers it there;
  one that misses is the part's outline and stays a visible edge, as does an undecided ray and an
  edge between two faces of an ambiguous reference. A breaking edge's pieces leave `pieces` and are
  joined, their ranges united on the shared flat curve, into one piece in `ViewLines::breaks`: the
  break line is drawn in place of the edge, never in a band beyond it, since a band would need the
  neighbouring faces' lines clipped to it. `bounds` covers the kept pieces and breaks. Measuring
  reads the kept pieces only (no `uncropped`), so a dimension on a breaking edge is lost until the
  view is made whole.
- `drawn_break_lines(lines, placed)` is each break on the sheet (ISO 128-20 type 01.1 with a
  zigzag): the piece sampled at a 0.05 mm sheet chord, run on `BREAK_OVERSHOOT` (2 mm) past each
  end no other break meets, with one zigzag at its middle, `ZIGZAG_RUN` (4 mm) long and
  `ZIGZAG_RISE` (1.75 mm) each side, when the line is at least twice that run. The canvas draws it
  thin in `text`, export writes it on `Layer::Break`, and the clearance counts it as a line.

## Dimensions and notes (`drawing_dimensions.rs`)

- Measuring works on the view's `ViewLines`, exact projections in orthographic views: `seen_edge`
  gathers the pieces whose `ViewSource::Edge` carries the name (visible and hidden alike) into one
  `SeenEdge`, the union of their ranges on the shared flat curve; pieces of that name from two
  different edges are `AnnotationProblem::EdgeAmbiguous` (never a guess), none is `EdgeGone`. A
  detail view measures on its parent's unclipped lines (`measured_lines_of`), so its ends are the
  edge's, not the circle's. A cropped view measures on its `ViewLines::measured()`, the lines before
  the crop, so a partly cropped edge keeps its true length and ends; but a dimension or centre mark
  referring to an edge or outline with no piece left in the cropped view is lost (`cropped_away`:
  `EdgeGone` or `OutlineGone`), as when the edge is gone from the model: a dimension reads `?`, a
  centre mark is left out. Notes' and callouts' leaders read the view's own lines through
  `seen_edge`, so an edge the crop removes is `EdgeGone` for them too, with no leader drawn: a
  callout reads `?`, a note keeps its text. A partly cropped edge is pointed at where it shows, and
  widening or removing the crop brings every one of them back
  (`a_callout_and_a_note_leader_on_an_edge_the_crop_removes_are_lost_until_it_is_widened`).
  `centre_targets` offers what the view shows (names from
  its own pieces) with the geometry measured whole. The isometric view (and a detail of it) measures
  nothing (`is_measured_view`, `Isometric`), since it is not drawn true to size.
- `dimension_geometry` turns a measure into a `DimensionGeometry` in view coordinates: a spot is
  an end of a straight or open edge (a whole circle has none: `NoEnd`) or the centre of a round
  one (`Curve2::Circle`, or an ellipse whose radii agree to a millionth; else `NotRound`); a
  `Parallel` pair must agree in direction to a sine of 1e-6 (`NotParallel`), its witness points
  the `place` clamped onto each edge; an `Angle` meets at the lines' crossing (`NoAngle` when
  parallel) and takes, of the four angles, the one the `place` lies in, under π. A
  `CylinderDiameter` reads its face with the centreline's `cylinder_axis` (`drawing_centres.rs`:
  `OutlineGone`, `EdgeAmbiguous`, `NotCylinder`) and is `Linear` square across the two outline
  lines at the `place` clamped onto the axis's extent; its value is twice the radius the model's
  surface has, never the drawn lines' distance: `lines_seen` keeps `ViewLines::cylinder_radii`,
  the radius of every outlined face whose surface is a `Surface::Cylinder`, by `FaceName` (one face
  per name once `cylinder_axis` has passed), and a face without one is `NotCylinder`. A detail
  carries its parent's.
- `pick_edge` finds the nearest edge piece within reach of a sheet point across the placed views,
  `pick_line` the nearest edge or outline as a `LinePick` (a `SeenLine`: `Edge` or `Outline`), and
  `seen_line` the pieces it draws; `dimension_from_picks` takes two `LinePick`s: one cylinder's
  outline twice (either line, since both carry its face's name) is its `CylinderDiameter`, refused
  as `DimensionRefusal::NotCylinder` when the outline is not a cylinder's (a cone's sloping lines),
  and an outline with an edge or another face's outline is `OutlineAcross`. Of two edges, one
  straight edge twice is its length, one
  round edge twice its diameter (whole) or radius (arc), two straight edges `Parallel` or `Angle`,
  anything else `Linear` between each pick's nearest end or centre, its direction from where the
  place lies (`DimensionDirection::from_place`: within the points' span across is horizontal,
  within it up is vertical, else aligned). Picks in two views, in the isometric view or on a
  spline are refused in words (`DimensionRefusal`).
- `SheetPlan::annotate(drawing, lines)` lays every annotation out on the sheet into
  `SheetPlan::annotations` (`SheetAnnotation`: marks, one `SheetText` with its angle, the
  `SheetMeasure` export writes as a DXF dimension, and the `AnnotationProblem` if any), so the
  canvas and export draw the same thing; `plan_of` in the app calls it. Text is
  `DIMENSION_TEXT_HEIGHT` (3.5 mm) cap height. Arrowheads, extension lines with their gap and
  overshoot, the lift of the value above its line and `readable_angle` (readable from the bottom or
  the right) come from `caditor_sketch::annotation`, shared with sketch export. A linear
  dimension's line passes through the place, with extension lines only where a point is off it; a
  radial one leads from the centre (radius) or across (diameter) out past the arc toward the place,
  the value beyond; an angle is an arc through the place, with extension lines along each edge
  where the arc runs past it. A span too short is laid out by `annotation::SpanLayout` (ISO 129-1):
  without room for two arrows and their `ARROW_CLEARANCE` its arrows stand outside pointing in,
  the line running `ARROW_STUB` past each; without room for the value's width (`ValueLines::width`)
  and a `VALUE_CLEARANCE` each side the value moves outside beyond the arrow on the end the place
  lies toward along the line (the reading-right end from the middle), the line run on under it, at
  the same readable angle; `text_offset` still slides it. An angle does the same along its arc
  (the end the place lies toward from the arc's middle), the arc swept under a full turn; a radius
  or diameter whose radius has no room for one arrow (`arrow_fits`) points its arrows in from
  outside, a diameter's line run past the far side. The marks and texts hold the moved pieces, so
  bounds, `distance_to`, picking and export follow, and the DXF dimension's text point is the
  moved value's. A lost dimension is laid out at its place as a short line and its value as `?`
  (`R?`, `⌀?`, `?°`), with the problem; one whose view lines are still being worked out is left off
  until they are. A note stands at its place: each non-blank line is its own `SheetText`, centred
  on the place's x, the first at the place and each next one `line_pitch(NOTE_TEXT_HEIGHT)` (the
  lettering's pitch) lower, a blank line only leaving a gap; a leader runs from a shoulder beside
  the first line, past the block's widest line, to the middle of its edge with an arrowhead, or is
  left out with the problem when the edge is gone.
- Values keep clear of what the sheet draws, by sketch export's rule (`file-import-export.md`)
  without its lanes, since a sheet dimension's place is the user's (`drawing_clearance.rs`).
  `annotate` builds one `Clearance` per plan: texts go into an `annotation::Obstacles`, every box
  grown by `LABEL_CLEARANCE` (half a `DIMENSION_TEXT_HEIGHT`) shared between its sides; lines go
  into `SheetLines`, a grid of `LINE_CELL` (two text heights) cells over the sheet holding each
  segment in the cells it passes through, clipped to the sheet and a cell round it. The lines are
  every view's drawn pieces (`drawn_pieces` with the drawing's `hidden_lines`, curves sampled at
  `LINE_CHORD` on the sheet), the cutting lines and the plan's own marks and texts (frame, title
  block, view labels, detail circles); centre marks, notes and callouts are added next, then each
  dimension's texts and lines (extension lines, dimension line, leader, arc) as it is laid out in
  `AnnotationId` order (the list's order does not matter). Arrowheads go into a third index, a
  `SheetLines` of their own with each segment's owner, and an arrowhead crossing a value ranks as
  `OnText` (an arrow on a value is as bad as two values overlapping). A linear or angular
  dimension's arrows (`Laid::arrows`) depend on its span alone, never on the `Dodge`, and a value
  placed by hand never moves, so before any value is placed `annotate` lays every such dimension out
  once (`MeasuredDimension`, which also keeps the measured geometry the main pass reuses) and adds
  its arrows: every value then dodges every arrowhead, from dimensions before or after it, its own
  excepted. A radius or diameter's arrows turn with its leader, so they are added once it is laid
  out, and each of its tries also tests its own arrows against every text already in the clearance
  (kept, beside the `Obstacles`, as a `ValueGaps` of rotated boxes), an arrow on one ranking
  `OnText`, so the leader turns its arrows off earlier values, notes and labels. A value is tested
  against the lines only through the cells its box (the text's own rotated box grown the same)
  covers, so the work per try follows the lines near it, not the view's size (the tally test). A
  dimension's own lines are not in it while it is laid out and its own arrows are passed over by
  owner, so neither ever counts. A value as placed that is not clear is tried again with only its
  value moved (`Dodge`), never its line or place: a linear or angular one slides by `SLIDES` (a half
  and the whole of its room inside the span, keeping `LABEL_CLEARANCE` from the ends, each way) and
  a value set outside takes the other end; a radius or diameter turns its leader by `LEADER_TURN`
  (15°) steps each way up to half a turn, on an arc only within the arc it sees
  (`SeenEdge::seen_arc`, the `ArcSpan` in `DimensionGeometry::Radial`). Each try is a `Clash`:
  clear, on a line only, or on a text or arrowhead; the least is kept, the earliest among equals
  with the placed layout first, so a value goes over a line rather than another text or an arrowhead
  and stays as placed when nothing does better; nothing is left out. Section hatching is not avoided
  (it is broken instead, below). A dimension with a `text_offset` (not zero) is placed by hand and
  never moved, though later ones dodge it; a lost dimension's `?` stands at its place and is dodged.
  The marks and texts hold the chosen layout, so bounds, picking and export follow.
- Lines are broken round values once the whole layout has settled (ISO 129-1 interrupts a line
  rather than cross a value, ISO 128-50 stops hatching round inscriptions), so the dodge search
  above is unchanged and always works on whole marks. `SheetPlan::value_gaps` gathers a `ValueGaps`
  (`drawing_clearance.rs`): every text of every annotation the export writes (all but the lost ones,
  a note always), each as its own rotated box grown by the same margin as the clearance, indexed in
  `LINE_CELL` cells over the sheet so a line tests only the boxes in the cells it passes through
  (the hatching tally test). `annotate` ends with `break_lines_at_values`: each laid dimension's
  lines and arcs (extension lines, dimension line, leader, an angle's arc; `Laid` keeps them apart
  from its `arrows`, which come last in `marks`) are cut where they enter another annotation's box,
  exactly (segment clipping in the box's frame; an arc at its crossings with the box's sides) into
  the pieces outside it, a mark crossing nothing kept bit for bit. A dimension's own value never
  breaks its own marks (it stands lifted over its line by design), arrowheads are never broken
  (values dodge them instead, above), nor are centre marks, notes' and callouts' leaders or a lost
  dimension (skipped by its problem; its short line counts as a line). `drawn_hatching` takes the
  gaps and cuts every hatch line the same way, round every box whatever its owner; export and the
  canvas build them once per sheet or frame. Picking, bounds and the DXF dimension block follow the
  broken marks.
- `annotate_holding` takes the `ValuePlaces` an earlier layout chose and returns this one's; a
  held dodge is tried right after the placed layout, so it stays while nothing is better. The
  sheet canvas passes each frame's choice to the next while it shows a drag or a tool's preview
  (`plan_holding`), so a value dragged past a neighbour does not flip between sides as the search
  is redone, and forgets them once the preview ends: `annotate` and `plan_of`, which the canvas at
  rest and export use, hold nothing, so a layout follows from the drawing alone and a value let go
  may settle on the first clear try.
- A tolerance is laid out with the value (`value_lines`, `ValueLines`): plus or minus and a fit
  without deviations on the value's line (`20 ±0.1`, `⌀10 H7`); deviations stacked beside it at
  `DEVIATION_TEXT_HEIGHT` (2.5 mm), the lower one's foot on the value's, the upper above, the group
  centred where the value alone would stand; limits as two full lines, the lower where the value
  would be. `deviation_text` writes a deviation signed (`+0.015`, `−0.01` with a real minus) to four
  decimals at most, and nothing as `0`. A fit whose size is past the table is written alone.
- `SheetAnnotation` holds several `texts` (`text()` is the first, `content()` all joined): bounds,
  `distance_to` and `text_corners` cover every one, at either anchor; an annotation with no marks
  and no text has no bounds and is never picked.
- `moved_annotation` moves a dimension's place by a sheet vector over its view's scale and a note
  or callout by the vector, clamped into the view area like positions; a centre mark does not move.
  `annotation_at` finds the nearest within reach (text box or any mark).

## Baseline and ordinate sets (`drawing_sets.rs`)

- `set_geometry` reads the origin and each member on the view's measured lines as a linear
  dimension's ends (`seen_edge`, `SeenEdge::spot`, `cropped_away` for a cropped view): a view gone
  or the isometric view loses the whole set (`ViewGone`, `Isometric`), as does an origin that
  cannot be read; a member that cannot be read is lost alone. `SetGeometry::values` measures along
  the axis from the origin: a baseline member's distance (`Degenerate` at nothing), an ordinate
  member's signed coordinate. `set_value_text` writes them, an ordinate below zero with a real
  minus.
- `SheetPlan::annotate` lays every set out (`sheet_set`) after centre marks, notes and callouts and
  before the dimensions, each set as one `SheetAnnotation` per value, all keyed
  `Annotation::DimensionSet(id)`, so a lost member is drawn, counted and exported lost alone; its
  texts and lines go into the clearance (`Clearance::add`), so dimensions dodge them, and its values
  into `ValueGaps`, so other dimensions' lines and hatching break round them. Sets never dodge
  (their stacking is their layout) and their own lines are never broken.
  `SheetPlan::annotation_bounds` unions a set's pieces for the picked and hovered outline;
  `annotation_at` and `moved_annotation` (the place by the vector over the view's scale) treat it
  as one annotation.
- Baseline (ISO 129-1 parallel dimensioning): the members sorted by value each get a linear
  dimension from the origin (`linear_on_sheet`, with its arrows, extension lines and `SpanLayout`,
  measure `SheetMeasure::Linear`), the shortest on the line through the place and each next one
  `BASELINE_SPACING` (7 mm) further from the points (away from the mean height of the origin and
  members across the axis), so shorter ones stand inside and no extension line crosses a value.
- Ordinate (ISO 129-1 running dimensions, simplified): the origin reads `0` and each member its
  coordinate, every value written along its extension line (`readable_angle`) beyond the common
  line through the place, `LEADER_TEXT_GAP` past it, with no dimension lines or arrows. The values
  are sorted along the axis and spread by `spread_apart`, the least-squares placement keeping
  neighbours `ORDINATE_PITCH` (5 mm) apart (pool-adjacent-violators on positions less their rank
  times the pitch), so crowded values move as little as they can and others stay on their point.
  A moved value's extension line runs straight from its point (`EXTENSION_GAP` clear), then jogs
  diagonally over `JOG_RUN` text heights to the value's position `JOG_LEG` text heights before the
  common line (`ordinate_leader`).
- A lost member, or every value of a set lost whole, is a short line and `?` with its problem: a
  baseline one on the next free level at the place, an ordinate one a pitch past the last value.
- `set_point_at` turns an `EdgePick` into the `EdgePoint` the tool stores (the nearest end of a
  straight edge, the centre of a round one; a spline or the isometric view is a `DimensionRefusal`),
  with its view coordinates. `SetAxis::from_place` takes the axis whose span the place lies across
  (horizontal when the place is above or below the points, vertical beside them, else along their
  wider spread) and `default_set_place` stands `SET_STANDOFF` (10 mm on the sheet) below or left
  of the points' box.

## Centre marks (`drawing_centres.rs`)

- `centre_geometry` reads a target on the view's measured lines (a detail's parent's, like a
  dimension): a circle is `seen_edge` round (`NotRound` otherwise); a cylinder gathers the
  silhouette pieces of its `FaceName` (`OutlineGone` with none, `EdgeAmbiguous` from two faces),
  which must be straight, parallel to a sine of 1e-6 and lie on exactly two lines (`NotCylinder`
  otherwise), the axis running midway over their joint extent. A centre mark is two lines through
  the centre along the sheet's axes reaching `CENTRE_OVERSHOOT` (2 mm) past the rim, a centreline
  the axis reaching that past each end, both drawn as long-dash-dot chain lines. A lost one is
  kept, laid out with no marks and its problem, so it is not drawn and the panel names it.
- `centre_targets` finds every whole circle seen round (one per centre, the largest, so a hole's
  two ends or a counterbore share one mark) and every cylinder seen from the side (one per axis,
  the longest); `new_centres` leaves out what the view already marks. `pick_centre` picks the
  nearest edge or silhouette (`nearest_piece`, which `pick_edge` also uses) and makes it a target
  with `centre_target_at`.

## Callouts (`drawing_callouts.rs`)

- `callout_feature` finds what an edge belongs to in the drawn bodies: a Thread whose face
  resolves to one of the edge's faces first, else the hole whose feature made one of them (the
  original of a patterned copy); anything else is `CalloutRefusal::NotAHole`.
- `callout_lines` reads the feature now, with the evaluation's parameter values, into `CalloutLine`s
  of text and `CalloutSymbol`s (⌀, ↧ depth, ⌴ counterbore, ⌵ countersink): a Thread feature gives
  its designation and depth alone; a hole gives a tapped hole's thread designation and depth first
  (its own depth, else the hole's), then the bore (`⌀d ↧depth`, the depth only when blind; a slot as
  width × overall length), then a line per counterbore or step (`⌴⌀d ↧depth`) or the countersink
  (`⌵⌀d × angle°`). Holes sized by circles take their circle's diameter (and scale the heads like
  the feature); when the circles differ the hole's point is found from the edge's face origin
  (`Hole::point_of`). A feature gone is `FeatureGone`, an expression that does not evaluate
  `CalloutValue`. `callout_texts` reads every callout of a drawing; the app passes them to
  `SheetPlan::annotate`, so the plan follows hole edits each time it is laid out.
- A callout is laid out as lines of `CALLOUT_TEXT_HEIGHT` text centred on `at`, symbols drawn as
  marks in the text's place (Inter has none of these glyphs, and marks come out the same in every
  format), and a leader from a shoulder beside the first line to its edge: on a circle seen round
  it ends on the rim pointing at the centre, else at the edge's nearest point. A lost feature or
  edge makes it `?` with the problem and no leader; a view still being worked out leaves only the
  leader off.

## Clipping, details and crops (`drawing_clip.rs`, `drawing_details.rs`)

- A `Clip` is a `Disc` (a detail's circle) or a `Rectangle` (a crop), and `clipped_pieces` keeps
  the pieces inside either: a line by exact segment clipping (`Clip::clip_segment`: the circle's
  quadratic, or the box's slab clipping `clip_span` shared with `drawing_clearance.rs`), any other
  curve by sampling (chord a thousandth of the clip's size, the radius or half the shorter side, at
  most 2° apart) and bisecting each crossing of the boundary to full precision (`BISECTIONS`), so a
  kept piece's ends lie on the boundary, and a periodic curve crossing its seam comes out as two
  pieces. Pieces whose box misses the clip are skipped first; it polls `interrupt::check` per
  piece. `drawn_hatching` clips a section's hatch lines on the sheet to `ViewLines::clip` scaled
  onto the placed view, before breaking them round the values.
- `detail_view(detail, parent)` keeps the pieces of the parent's lines before any crop
  (`measured()`) inside the `Disc` of the circle. The result is a `ViewLines` of view
  `Detail(letter)` with `bounds` the circle's box, the parent's `section` (so hatching and the
  no-hidden-lines rule carry over) and `clip` the disc. It runs under `catch_unwind`. The parent
  being unavailable is `DrawingViewError::ParentFailed` or `ParentNotDrawn`. The parent's
  `breaks` are clipped the same way, though no detail enlarges an auxiliary view today.
- `cropped_view(lines, crop)` keeps the pieces inside the crop's rectangle, of the view's own kind
  (`view`, `section`, `cylinder_radii` carried), with `bounds` the kept pieces' box, `clip` the
  rectangle, `breaks` clipped like the pieces and `uncropped` the lines before it (`measured()` reads them, and is the lines
  themselves when not cropped), for measuring and for details. A crop keeping nothing is
  `CropHoldsNothing`. Runs under `catch_unwind`. A cropped view's box on the sheet is its kept
  lines', so the layout, alignment of projected views (by model coordinates), cutting lines, picking
  and export all work on the cropped view as on any other; no border is drawn round it.

## Sections (`drawing_sections.rs`)

- `SectionView::resolve(document, evaluation, values)` gives a `ResolvedSection`: the `reference`
  plane (`principal_cut` for a principal plane, through the origin; `datum_plane` for a datum; the
  face's plane, outward normal, for a face) and
  the `ResolvedPlace`. A datum resolves to `DrawingViewError::DatumMissing` (not in the document),
  `DatumNotPlane` (a feature that is not a datum plane), `DatumNotBuilt` (failed, suppressed,
  rolled back or with no result yet; an outdated datum keeps its last plane) or `DatumFacesParent`
  (its normal not square to the parent's look, `tolerance::perpendicular`), each naming the datum
  in words. A face resolves through `drawing_auxiliaries::attached_face` (shared with auxiliary
  views) to `SectionBodyMissing`, `SectionBodyNotBuilt`, `SectionFaceLost`,
  `SectionFaceAmbiguous`, `SectionFaceNotFlat` or `SectionFaceFacesParent`, each naming the body;
  the panel adds what to do (`drawing_section_faces::remedy` in the app).
  `edge_on_datums(document, evaluation, view)` lists the datum planes the panel offers.
  The resolved plane is part of the app's key for the view, so a datum or face that moves redoes it.
  `ResolvedSection::steps` holds each step's `at` and evaluated offset (`ResolvedStep`), empty
  for any other section and from `principal_cut`, and `ResolvedSection::arm` an aligned section's
  evaluated angle in degrees; `ResolvedSection` is `Clone`, not `Copy`.
- `section_view(section, resolved, solids)` places the cutting plane (`cutting_plane`: the
  reference's origin moved along its normal by the offset, or by the bodies' centre's height over
  it, normal along the look),
  sorts each body by its box's heights over it (`split::heights`): wholly in front is left out,
  wholly behind kept whole, across it cut by `split::half_space_solid` under the reserved id
  `SECTION_CUT` and kernel `boolean` intersection (empty left out). No body cut is `PlaneMisses`;
  a failing half space or boolean is `CuttingSpace` or `Cut`, a cancel `Cancelled`, a panic
  `Panicked`; it polls `interrupt::check` between bodies. The kept bodies go through the same
  `lines_seen` as a standard view; `ViewLines::section` holds the `cutting` plane and a
  `HatchRegion` per cut body: the boundary of its cut faces (`section::is_cut_face` of
  `SECTION_CUT`) sampled at the view's tolerance into segments in view coordinates, at
  `HATCH_ANGLES` 45° and 135° alternately per cut body (ISO 128-50 neighbours told apart). A plane
  flush with a face of the body (a section through a step's face at offset 0) makes the boolean
  merge the cut into that face, so the region also takes the boundary of every kept face lying on
  the cutting plane facing the viewer and of every face of the body before the cut lying there
  (`on_cutting_plane`): filled even-odd, that leaves the material cut and not the face it is flush
  with.
  `drawn_pieces` of a section leaves hidden pieces out whatever the drawing says.
- A half section (`SectionView::extent` `Half`) removes only the quarter in front of the plane on
  the cut half: `symmetry_of` resolves the `SymmetryLine` (`axis`, `at` and `plane`, the plane
  through the line square to the view with its normal toward the cut half; through the centre takes
  the drawn bodies' box centre in the view), `half_side_of` keeps a body whole when it lies behind
  the cutting plane or wholly on the seen half and leaves it out when wholly inside the quarter,
  and the rest lose `removed_quarter`: a box made by `split::rectangle_solid` on a frame at the
  line on the cutting plane (normal the look, x toward the cut half), reaching from the line past
  the body across and from the plane past its near side, extruded under `SECTION_CUT`, taken away
  by a `Difference` boolean. The quarter's cap on the cutting plane is a `StartCap`/`EndCap` face
  of `SECTION_CUT`, so `is_cut_face` hatches it and nothing on the seen half; its face along the
  symmetry line is a `Side` face, seen edge-on, and every edge bounding it (`bounds_face` with
  `is_symmetry_face`)
  is dropped from the view's pieces, since ISO 128-50 divides the halves by the centre line, not
  an outline. Hidden lines stay out of both halves as in any section. `SectionLines::symmetry`
  keeps the line; a detail carries it with its parent's `section`. `drawn_symmetry_line(lines,
  placed)` is it on the sheet: across the view's `bounds` along the line, `CENTRE_OVERSHOOT` past
  each end, clipped to a detail's circle or a crop like hatching, none when the line misses the
  bounds; the canvas draws it chained, export writes it on `Layer::Centre`, and the clearance
  counts it as a line.
- A stepped section (`steps_of`: a `Run` per stretch between steps, each with its cutting plane,
  and a `CutStep` per step, the `boundary` plane square to the step axis through `at` and the
  `cutting` plane beyond, kept as `SectionLines::steps`) removes one tool per body instead of a
  half space: `stepped_side_of` merges the runs the body reaches into `StairRun`s (equal depths
  joined, depths clamped to half a margin past the body so a plane missing it still makes a valid
  stair) and keeps the body whole when it lies behind every plane, leaves it out when in front of
  every one, and otherwise takes away `stair_solid`: a staircase profile in the plane of the step
  axis and the look (from a margin in front of the body to each run's depth, with a wall at each
  step), extruded across the body under `SECTION_CUT`, by one `Difference` boolean. Each run's cap
  is a `Side` face of `SECTION_CUT` with the entity `plane_entity(run)` and each wall the next odd
  entity, so `is_step_cap` hatches the caps and every edge bounding a wall (`is_step_wall`) is
  dropped from the view's pieces: ISO 128-44 draws the planes as one, without the change of plane.
  One `HatchRegion` per body holds every run's caps, side by side, at the body's angle; a face
  flush with a run's plane is filled even-odd as for one plane, its boundary and that of the kept
  faces on the plane clipped to the run's stretch (`CutBody::flush_edges`, `clipped_to`: the
  segments cut to the stretch and closed along each step line the face reaches past, by pairing
  its crossings of that line), so a tread reaching past a step is hatched where the plane cuts
  beside it and nowhere it is merely flush.
- An aligned section (`arm_of`: the axis through `through` on the cutting plane, along
  `out × look` where `out` is the step axis toward the `arm` side; the second plane leaves it
  along `out` turned by the signed angle, `turn.sign()` times the angle, about that line, with the
  look turned alike) keeps two `Wedge`s of each body: the first between the first plane's half
  (`-out`) and the bisector of the kept angle between the planes (the look turned by half the
  angle), the second between that bisector and the second plane, each a convex fan profile round
  the axis (`wedge_solid`: a cap line, rim lines circumscribing a circle past the body, at most
  60° each, and the split line back to the axis) extruded along it past the body under
  `SECTION_CUT`, kept by an `Intersection` boolean (`wedge_side_of` keeps a body whole or leaves it
  out by its box against the wedge's two inward normals). Splitting at the bisector shares the
  material out with no overlap whatever the angle. The second wedge's piece, whole or cut, is
  turned back about the axis by the angle (`Solid::transformed`, failing as `ArmTurned`) onto the
  first plane's other half, so a feature on the second plane is drawn at its true distance from
  the axis, and its lines are those seen after turning, hidden lines left out as in any section.
  Each wedge's cap is the `Side` face of entity `ARM_CAP` and its split face entity `ARM_SPLIT`:
  every edge bounding a split face (`is_arm_split`) is dropped, so no line marks the axis between
  the two caps. One `HatchRegion` per body (`CutBody::body`) holds both caps at the body's angle;
  a face flush with either plane is filled even-odd as for a stepped run, its boundary turned with
  the piece and clipped to its half of the view (`Wedge::half`, `clipped_to`). `SectionLines::arm`
  keeps a `CutArm` (the axis point, the first plane's direction away from it, the second plane's
  and its look) for the cutting line.
- `hatch_lines(region, placed)` works on the sheet: lines at the region's angle `HATCH_SPACING`
  (2.5 mm) apart on the sheet whatever the scale (fewer, wider apart, past `MOST_HATCH_LINES`),
  each scan line cut even-odd against the boundary segments (half-open crossings, so a vertex
  counts once). Export and the preview both call it through `drawn_hatching(lines, placed, gaps)`,
  which clips to a detail's circle and breaks the lines round the plan's `ValueGaps`.

## Sheet (`drawing_sheet.rs`)

- `lay_out_sheet(drawing, fields, extents, cuts)` is pure layout in millimetres, origin bottom left.
  ISO 5457 frame: 20 mm filing margin on the left, 10 mm elsewhere (20 mm on A0 and A1), centring
  marks at each side's middle. Title block `TITLE_BLOCK_WIDTH` by `TITLE_BLOCK_HEIGHT` at the
  frame's bottom right: Title (falling back to the model's name), Part number, Revision,
  Organisation, Drawn by (author), Drawing (its name), Scale, Size, Projection with the ISO 128
  symbol drawn as marks, Units (mm) and Sheet 1 / 1 (`TitleFields::of` the model properties, the
  Revision cell taking the newest revision's mark instead when the drawing has any). Text
  heights are cap heights; widths come from `caditor-lettering`'s Inter (`text_width`), so an
  overlong value is shrunk to 2 mm then cut with an ellipsis, never run past its cell.
- A drawing with revisions has an ISO 7200 revision table on the title block, as wide, its header
  row (Rev., Description, Date, Approved; columns 15, 95, 30 and 40 mm) on the block and one
  `REVISION_ROW` (6 mm) row per revision above it, newest on top, text at `REVISION_TEXT_HEIGHT`
  (2.5 mm) fitted to its cell like the title block's. It is marks and texts of the plan like the
  title block (so values dodge it and every export writes it), and `SheetPlan::revision_table` is
  its box. `SheetPlan::layout_area` is the view area above it (`revision_table_height`): the
  automatic layout and `Fit` work in it, so they keep views off the table. `view_area` stays the
  area above the title block alone, whatever the revisions, and is the anchor of every position,
  note and callout place and their clamping, so adding or removing a revision never moves what the
  user placed (`adding_revisions_leaves_views_and_notes_placed_by_hand_where_they_stand`); a view
  placed by hand over the table stays there for the user to move.
- Views sit in a 3 by 3 grid of the view area: the front in the middle, the others lined up with it
  by projection (first angle: top below, right view on the left; third angle the opposite), the
  isometric top right; each row and column as wide as its largest view, `VIEW_GAP` between. Section
  and detail views stand in a column right of the grid (`SideColumn`), as wide as the widest,
  sections first and then details in the drawing's order, each under its label ("A–A" or "B (2:1)",
  `SECTION_LETTER_HEIGHT`), the column centred down the view area. A detail is placed at its own
  scale (`DetailScale::ratio_at` the sheet's), so the column's size depends on the sheet scale; the
  label rows and gaps are fixed sheet lengths. `Fit` takes the largest preferred ratio at which the
  grid and the column fit (`Grid::fits`, tried from 50:1 down); a chosen ratio that does not fit
  still lays out, with `SheetPlan::fits` false for the app to say so.
- `lay_out_sheet`'s `cuts` are `SheetCut`s by letter (`SectionLines::sheet_cut`: each finished
  section's cutting `plane` and, for a half section, `half`, the symmetry line's plane; an
  auxiliary view's face plane converts with `From<Plane>`). A section's
  `CuttingLine` on the parent view (ISO 128-44) runs across the parent's extent
  `CUTTING_OVERSHOOT` past it each way, as a chain line with `CUTTING_END` thick ends; open arrows
  (`SheetMark` lines) touch each end pointing the way the section looks and the letter stands
  beyond each tail. A half section whose symmetry plane the parent sees edge-on (`Trace::turn`:
  its normal square to the parent's look) draws only the cut leg: the chain from the turn, where
  the symmetry plane crosses the cutting line (clamped to the parent's extent), to the overshoot
  on the cut side, a thick end there and a thick leg of `CUTTING_END` at the turn running along the
  symmetry plane toward the viewer's side (against the arrows), and one arrow and letter at the
  outer end. One whose symmetry plane the parent sees face on runs across the whole view as a full
  section does, since there the cut covers the whole trace. A stepped section's line
  (`Trace::stepped`, `SheetCut::steps`) follows each plane's trace, turning square at each step
  where its boundary crosses the parent (clamped to the parent's extent; a step to the same plane
  makes no turn), with `CUTTING_OVERSHOOT` past each end; `turn_strokes` draws it thick for
  `CUTTING_END` (at most half the segment) at both ends of every segment, so at its ends and both
  sides of every change of direction, with an arrow and letter at each end. An aligned section's
  line (`bent_chain`, `SheetCut::arm`) runs from `CUTTING_OVERSHOOT` past where the first plane's
  half leaves the parent's extent to the axis and on along the second plane to the same overshoot
  past the extent (`box_exit`), thick at both ends and both sides of the bend (`turn_strokes`),
  the arrow at the first end pointing along the section's look and at the second along the second
  plane's. `CuttingLine::chain` is the polyline (two points but for a stepped or aligned line) and
  `ends` the thick strokes. A section whose
  parent is not on the sheet (or not yet worked out) is in `SheetPlan::unmarked`.
- `cuts` also carries each finished auxiliary view's face plane by its letter (the letter pool is
  shared, so keys never clash; `cutting_lines` reads only sections'). An auxiliary view whose parent
  is drawn and placed and whose face is still seen across it (`seen_across`: the normal's direction
  on the parent's sheet) stands in projection: started on the parent's origin, it is pushed along
  `along` (`across`, negated in first angle so it lands on the far side of the parent as a top view
  does) by `clear_distance`, past the parent and every view already placed, `VIEW_GAP` clear.
  `SheetPlan::projected` records each one's `Projected` (`letter`, `parent`, `along`, and `aligned`:
  its origin on the parent's projection line within `ALIGNED_SLACK`). One whose parent is not drawn
  or whose face no longer projects stands in the side column, after the sections and before the
  details (`SideKind::Auxiliary`, no side label). `Fit` tries the preferred ratios as before and
  takes the largest at which every projected auxiliary view also lands inside `layout_area`; when
  none does, the auxiliary views that stray out of it at the largest fitting ratio go to the side
  column instead (a second pass of `Placing::arrange`), so a crowded sheet keeps its scale. Whether
  one strays is judged from its automatic spot, before its stored position applies, so placing it
  by hand never changes the scale.
- An auxiliary view not aligned (placed off its line by hand, or in the column) is lettered:
  its letter above it (`SECTION_LETTER_HEIGHT`, `Marking::label`) and an arrow with the same letter
  on the parent (`arrow_off`: from where the face's middle falls on the parent, out of the parent's
  box along `across` by `LETTER_GAP`, pointing back at the parent, the way the auxiliary looks). One
  whose parent is not placed is in `SheetPlan::unmarked`. An aligned one has neither: ISO 128-30
  leaves a view in projection unlabelled.
- A detail's circle is a `SheetMark::Circle` on its parent's placed view (the circle scaled by the
  parent's scale) with the letter outside it up and to the right, and again round the detail view
  in the column; a detail whose parent is not placed has no circle on a parent.
- Placing by hand (`by_hand`) runs after the automatic layout, which it never changes: the grid,
  the column and the `Fit` scale come from the automatic layout alone, so a view without a position
  stands exactly where it did before positions existed. A placed view's box centre is put at its
  position (clamped into the view area). `PlacedView::extent` is the view's box on the sheet.
  `ViewMovement` says how a view may move: with the front drawn, the top view moves only up
  (`Up`, its x stays the front's) and the right and left views only across (`Across`, their y
  stays the front's); everything else, auxiliary views included, and every view when the front is
  not drawn, is `Free`.
  An aligned view without a position follows the front's shift whole, one with a position takes
  its own coordinate along its axis and the front's across it. `SheetPlan::moved` turns a drag
  into positions: it keeps only the allowed part of the motion, and moving the front also shifts
  the stored positions of its aligned views, so dragging the front carries every aligned view.
  An auxiliary view dropped within `ALIGN_SNAP` (3 mm) of its parent's projection line snaps onto
  it (`snapped`), and moving a parent (or the front carrying it) shifts the stored position of each
  auxiliary view projected from it by the same motion, so a placed auxiliary view keeps its line.
  Side-column labels and the circle round a detail view are drawn from the final placed box
  (`side_labels`), so they travel with a placed view; cutting lines and circles on a parent follow
  the parent where it stands.
- Positions are kept from the view area's middle rather than as offsets from the automatic place,
  because the automatic place moves whenever any view is added, removed, resized or rescaled,
  which would drag a hand-placed view with it; and rather than from the sheet's corner, because a
  change of sheet size or orientation then keeps the arrangement centred where the automatic
  layout also centres its views, the clamp holding any view that would fall off a smaller sheet at
  its edge. A scale change grows each placed view about its own centre.

## File (`caditor-file/src/drawings.rs`)

- The optional document-level record `drawings` (`file-format.md`), written only when there is one,
  keys as text (`SheetSize::key` and the like) so an unknown value is a reported fallback, each
  drawing `Lenient`. Journal: snapshot field `drawings`, edit `set_drawings`. Loading repairs and
  reports: an unreadable drawing, one past `MAX_DRAWINGS` or with a repeated id is left out, names
  are repaired like saved views', unknown size, orientation or projection take the default, an
  unusable scale fits, unknown views and unstorable bodies are dropped; `next_id` becomes at least
  `first_free_id`. Models from before drawings read with none (the corpus holds
  `model-1/drawings.caditor` and `journal-1/drawings.journal`).
- Each drawing's `sections`, `details`, `auxiliaries`, `positions`, `crops`, `dimensions`, `notes`, `centres`,
  `callouts` and a dimension's `tolerance` are fields written only when there is any, each record
  `Lenient`, so drawings from before a field read without it and an older reader drops it, losing
  only what it holds (nothing computed depends on them; for `positions`, only where the views were
  placed). Corpus files named below sit under `model-1/` (`.caditor`) and `journal-1/` (`.journal`).
- `sections`: loading repairs a section as `file-format.md` says (letter, parent, plane and place
  each fall back, with a report). A datum section writes `plane` `datum` (`SectionPlane::DATUM_KEY`)
  and `datum`, the feature id, a field written only for it, so a principal section's record is
  what it was before datums. An older reader, not knowing `datum`, falls back to a principal plane
  with a report; a `datum` plane with no id or one past the storable ones does the same now. A
  datum the model lacks is kept (its section fails alone, as after a deletion). The corpus holds
  `section-datums` (model only). A face section writes `plane` `face` (`SectionPlane::FACE_KEY`)
  and `face`, the face's attachment record as an auxiliary view's, a field written only for it; an
  older reader falls back to a principal plane with a report, and a `face` plane whose face is
  missing, unreadable or on a body id past the storable ones does the same now. The corpus holds
  `section-faces` (model only). A section's place is written `offset` (a number) when the
  expression is a plain number, which older readers still read, else `expression` in stored text;
  loading repairs an expression that does not read or names a missing parameter
  (`restore_drawings` is given what exists) to the centre, with a report. The corpus holds
  `section-views` and (model only) `section-parameter-offsets`. A half section writes `half`
  (`axis` and `cut` keys, `at` only when not through the centre), a field written only for one, so
  a full section's record is what it was before; an older reader drops it and draws a full
  section. Loading makes an unreadable `half` a full section, an unknown axis vertical, an unknown
  cut `high` and an unusable `at` the centre, each reported. The corpus holds `half-sections`.
  A stepped section writes `steps`, a list of `at` and `offset` (a `PlaceRecord`, `offset` or
  `expression` as the place), a field written only for one; an older reader drops it and draws a
  full section. Loading leaves out, together in one report, a step that is unreadable, out of
  range, `centre`, naming a missing parameter, not `MIN_STEP_SPACING` past the one kept before it,
  or past `MAX_SECTION_STEPS`; with none left the section is full, reported. A record with both
  `half` and `steps` keeps the half and drops the steps, reported. The corpus holds
  `stepped-sections`. An aligned section writes `aligned` (`arm` and `turn` keys, `angle` as
  `degrees` for a plain number or `expression` in stored text, `at` only when not through the
  centre), a field written only for one, so an older reader draws a full section. Loading makes an
  unreadable `aligned` a full section, an unknown arm `high`, an unknown turn `away`, an unusable
  `at` the centre and an angle that does not read, is plain and outside 0° to 180°, or names a
  missing parameter `DEFAULT_ARM_ANGLE`, each reported; a record with `aligned` and `half` or
  `steps` drops the alignment, reported. The corpus holds `aligned-sections`.
- `details`: a detail is `letter`, `parent` (`standard` with a view key, or `section` with a
  letter), `centre` as two numbers, `radius` and `scale` (`enlarged` or `ratio`). Loading takes the
  letters the sections left (a repeated or unusable letter takes the next free one), leaves out
  with a report a detail that is unreadable, past `MAX_DETAIL_VIEWS`, whose parent is unknown or a
  section the drawing lacks, or whose circle cannot be used, and gives an unusable scale
  `Enlarged`. The corpus holds `detail-views`.
- `positions`: a list of `view` (`standard` with a view key, `section` or `detail` with a letter)
  and `at` (two numbers). Loading leaves out, with one report per drawing, a position that is
  unreadable, names a view the drawing lacks, repeats a view or lies past `MAX_VIEW_PLACE`. The
  corpus holds `placed-views`.
- `crops`: a list of `view` (as positions write it), `min` and `max` (two numbers each). Loading
  leaves out, with one report per drawing ("drawn whole"), a crop that is unreadable, names a view
  the drawing lacks or a detail, repeats a view or is not usable (`ViewCrop::is_usable`). Drawings
  from before it read with every view whole, and an older reader drops the field, drawing every
  view whole. The corpus holds `cropped-views`.
- `dimensions` and `notes`, with `next_annotation` written when not zero. A dimension is `id`,
  `view` (as positions write it), `measure` (`linear` with `from` and `to`, each `edge` as hex and
  `spot` key, and `direction` key; `parallel` or `angle` with `first` and `second`; `radius` or
  `diameter` with the edge; `cylinder_diameter` with the face as hex, which an older reader leaves
  out as an unknown measure, reported), `place` (two numbers), `decimals` and `text_offset` (when
  not zero); a note `id`, `text` (a newline stays one in the JSON string, so a one-line note reads
  as before and an older reader flattens a several-line one to one line), `at` and `leader` (when
  any: `view` and `edge`). Loading leaves out, with one report per drawing and kind, a record
  unreadable, with a repeated id, an unknown view or measure, an unreadable edge or a place out of
  range, an empty note or one out of range, and those past `MAX_ANNOTATIONS`; more decimals than
  the most are cut to it, an unknown direction is aligned, an overlong note is cut (each line
  tidied by `note_text`), an unreadable leader dropped (each reported); a dimension in a view the
  drawing lacks is kept, shown lost. `next_annotation` becomes at least the first free id. The
  corpus holds `dimensions-and-notes`.
- `auxiliaries`: a list of `letter`, `parent` (a view key, front when missing), `face` (the
  attachment record a sketch on a face writes, `format.rs`'s `attachment_record`) and `partial`,
  written only when true, so a whole view's record is what it was before partial views and an older
  reader draws a partial view whole. Loading takes
  the letters the sections and details left, leaves out with a report one unreadable, past
  `MAX_AUXILIARY_VIEWS`, with a parent not front, top, right or left, an unreadable face or a body
  id past the storable ones. Positions, crops and annotations name it as view `auxiliary` with a
  letter; an older reader, not knowing the field or that view key, drops the views and what names
  them with its usual reports. The corpus holds `auxiliary-views` and `partial-auxiliary-views`.
- `dimension_sets`: a list of `id`, `view` (as positions write it), `kind` (`baseline` or
  `ordinate`), `axis` (`horizontal` or `vertical`), `origin` and `members` (edge points as a
  linear dimension writes them, each member `Lenient`), `place` and `decimals`. Loading leaves out,
  with one report per drawing, a set unreadable, with an unknown kind, an unreadable origin or
  view, a place out of range, a repeated id (shared with every annotation) or no member left; an
  unknown axis is horizontal, unreadable or repeated members (or one equal to the origin) are
  dropped, members past `MAX_DIMENSION_SET_MEMBERS` cut and more decimals than the most cut to it,
  each reported. Drawings from before it read with none, and an older reader drops the field,
  losing only the sets. The corpus holds `dimension-sets`.
- `revisions`: a list of `mark` and, each written only when not empty, `description`, `date` and
  `approved`. Loading tidies each to one line, leaves out with one report per drawing a revision
  unreadable or without a mark, cuts a field past its most with a report, and leaves out those past
  `MAX_REVISIONS`, reported. Drawings from before it read with none, and an older reader drops the
  field, losing only the table and showing the model's revision in the title block. The corpus
  holds `revisions`.
- A dimension's `tolerance` (`symmetric` with a number, `deviations` or `limits` with `upper` and
  `lower`, or `fit` with its code and `deviations`), `centres` (`id`, `view`, `target` as `circle`
  or `cylinder` with a hex name) and `callouts` (`id`, `view`, `feature`, `edge` as hex, `at`).
  Loading drops a tolerance that does not read or would be refused, with a report, keeping its
  dimension; and leaves out, with one report per drawing and kind, a centre mark or callout
  unreadable, with a repeated id (shared with dimensions and notes), an unknown view or target, an
  unreadable name, a feature id past the storable ones or a place out of range. The corpus holds
  `centre-marks-callouts-and-tolerances`, and `cylinder-diameters` for a cylinder diameter.

## Export (`export/drawing_sheet.rs`, `export/pdf.rs`)

- `export_sheet(path, plan, views, hidden_lines, format, cancel)` builds one `Figure` at the sheet's
  real size from the same `SheetPlan` the app shows, so views placed by hand are written where the
  sheet shows them: view pieces on `Layer::Visible` and `Layer::Hidden`, hatch lines
  (`drawn_hatching`, clipped to a detail's circle and broken round the values) on
  `Layer::Hatching`, cutting chain lines on `Layer::Cutting` (a stepped or aligned one a polyline) with their thick ends on `Visible`,
  frame, marks (arrows included), title block and revision table on `Layer::Frame`, and the plan's
  annotations on `Layer::Annotation` ("Annotations", 0.25 mm): a dimension as one
  `Shape::Dimension` (a DXF `DIMENSION` with its own block, a `CylinderDiameter` a rotated linear
  one whose text keeps the `⌀`; marks and value in SVG and PDF, a tolerance's further texts in
  `Dimension::more`, drawn in the block, and the DXF text override all of them joined), a note or
  callout as its lines and texts, a baseline set's values each a `Shape::Dimension` like a linear
  dimension, an ordinate set's values as their lines and texts (counted in `dimensions`), and
  centre marks, centrelines and a half section's symmetry line on `Layer::Centre` ("Centre
  lines", 0.25 mm long-dash-dot like cutting lines, `DASHDOT` in DXF). A lost dimension, centre
  mark or callout is left out and a lost leader not drawn, each counted in `SheetExported::left_out`
  beside `dimensions`, `notes`, `centres` and `callouts`, which the export notice reports. Lines,
  circles, arcs and ellipses stay exact; other curves become polylines within the sheet chord and
  are counted in `SheetExported::approximated`. Auxiliary views are views like any, their letters
  and arrows marks and texts of the plan on `Layer::Frame`; a partial one's break lines are
  polylines on `Layer::Break` ("Break lines", 0.25 mm continuous), counted in
  `SheetExported::breaks`. Written atomically. `SheetFormat::of` reads the
  extension; an unknown one writes PDF.
- SVG is the page itself (`width`/`height` in mm, viewBox the sheet), strokes per layer (0.5 mm
  visible, 0.25 mm hidden dashed 3/1.5, 0.25 mm hatching and break lines, 0.25 mm cutting chain 12/3/0.5/3,
  0.35 mm frame); PDF the same widths and dash patterns. DXF names its layers with lineweights,
  a `DASHED` linetype on `Hidden` and `DASHDOT` on `Cutting`, so `parse_dxf` reads hidden lines
  as construction.
- PDF is caditor's own writer, no dependency: PDF 1.4, one page sized in points, millimetre
  coordinates through a `cm` transform, arcs and ellipses as Béziers, text as filled Inter outlines
  from `caditor-lettering` (no embedded font; a value's ⌀ is lettering's own outline, since Inter
  lacks it, `lettering.md`), the producer `APPLICATION` and nothing identifying the user.

## App (`drawings_panel.rs`, `sheet_canvas.rs`, `sheet_views.rs`, `sheet_export.rs`)

- Commands: Drawings (toggles the right-hand `DrawingsTool` panel), New drawing (of the bodies
  selected in the view or chosen in the tree, else every shown body; opens it), Export drawing
  sheet… (opens the panel and exports once the views are ready: the held export keeps the drawing
  it was started for, working out that drawing's views on its own `DrawingViews` while another is
  chosen, and a view that failed is named in a warning after the export, never reported as plain
  success) and Drawing sheet in the view
  (`Command::SheetInView`, a View toggle, in the View menu and the palette; refused with no
  drawing). Every setting in the panel is one
  undoable `changing_drawing`; Delete is undoable.
- `DrawingViews` works out each wanted view (standard, section, detail and auxiliary) on its own
  `drawing views` thread, keyed by the view (a section by its whole `SectionView`, its extent included, and its resolved
  place and steps, so a parameter edit redoes it and a failing offset is its outcome) and the drawn bodies'
  result `Arc`s, so a view is redone only when a body it draws or its section settings change; a
  newer basis bumps a shared ticket that interrupts the view in flight. A panic becomes `Panicked`.
  A detail is keyed by its `DetailView` and its parent's outcome `Arc` (by pointer), so it is redone
  when either changes, and is `Working` until the parent is done; a parent that failed or is not
  among the drawing's views gives `ParentFailed` or `ParentNotDrawn`. An auxiliary view is keyed by
  its `AuxiliaryView` (so ticking Partial redoes it) and its resolved face (`ViewJob::Auxiliary`,
  the resolve error its outcome),
  and `SheetViews::cuts` passes the finished ones' face planes to the layout. A crop is a job of its own
  the same way (`ViewJob::Cropped`, keyed by the `ViewCrop` and the uncropped outcome), so changing
  a crop never redoes the hidden lines; the view shows `Working` until it is cropped and its state
  is the cropped one, while details enlarge the uncropped outcome. A view that failed is shown
  failed, uncropped. A failing view is a callout
  naming it and why; the others draw as usual. Closing the panel or a new session forgets
  everything.
- The panel's Section views rows set each section's parent view (combo; a datum or face the new
  parent does not see as a line gives way to its first principal plane), plane (the two principal
  planes the parent sees as lines, Datum plane when `edge_on_datums` offers any or the section is on a
  datum: choosing it cuts through the first, `Offset` 0, and Face shown while it cuts along a
  face), Datum (a combo of the offered datums,
  shown for a datum section, "A deleted datum plane" when its datum is gone), Cut along
  (`drawing_section_faces.rs`, offered while the section cuts a face or a face is selected in the
  3D view, so a principal section's rows are no taller than before: the body the face is on, and
  Through the selected face, or Use the selected face on a face section, taking the one flat face
  selected as Add an auxiliary view does, cutting flush with it at `Offset` 0 or keeping the place
  when it already cuts a face; disabled with the reason on hover, `SectionFaceChoice`: none,
  several, not flat, seen face on by the parent, or the face it already cuts), Through Centre or
  Offset (switching takes the plane's current place from its reference) with a Distance value field
  (units and parameters, the value kept), Look the other way and Half section (checkboxes on one
  wrapped line, so a full section's rows are no taller than before), and Stepped, Aligned and
  Delete on the section's name line (`drawing_section_steps.rs`, `drawing_section_arms.rs`; a
  third checkbox would wrap the other line; the name line itself wraps only on a panel too narrow
  for it), Half section, Stepped and Aligned each disabled while another is ticked, with the
  reason on hover; a stepped section adds per step a Step N line with Remove step N and a grid of Step at
  (`length_row`, `step_at_field_id`) and Plane at (`expression_row`, `step_plane_field_id`, the
  expression kept), and Add a step (disabled at `MAX_SECTION_STEPS`). Ticking Stepped makes one
  step at the middle of the finished view along the step axis with the plane's current place
  (`Stepping`), Add a step one halfway from the last to the view's far side with the last's
  offset; removing the only step makes the section full; an aligned section adds a grid
  (`arm_rows`): Axis through (Centre, Offset: switching takes the axis's current place from the
  finished view, `Arming`) and Axis at (`length_row`, `arm_axis_field_id`), Second plane (the
  sides, named as a half section's cut half), Turns (Away, Toward) and Angle (`expression_row` of
  angle, `arm_angle_field_id`, the expression kept; an angle the document refuses is a failure
  notice); a half section adds
  a second grid (`half_rows`): Symmetry line (Vertical, Horizontal; turning it puts the line back
  through the centre), Cut half (Right and Left, or Upper and Lower, `CutHalf::name`), Line through
  (Centre, Offset: switching takes the line's current place from the finished view) and Line at
  (`length_row`, `symmetry_field_id`), each one undoable `changing_drawing`; Add a section view adds
  one. A section whose cutting line is not drawn (`unmarked`) is a warning callout; one whose datum
  or face cannot be used is an error callout saying what to do.
- The panel's Detail views rows set each detail's parent (the drawing's views and its sections,
  combo), centre across and up and radius (value fields: units and parameters, evaluated to a
  length when committed), and scale (twice the sheet's, or an ISO 5455 ratio), with Delete; Add a
  detail view puts a circle of a quarter of the parent's smaller side on the lower left corner of
  its box (where lines meet), on the first drawn view. Deleting a section deletes the details
  enlarging it in the same transaction, and with them the dimensions, centre marks and callouts
  on the section and those details and the leaders of notes pointing into them, and deleting a
  detail removes the same marks on it in its own transaction, so the letter the next section or
  detail takes brings none of them back. A note being edited belongs to the drawing it was
  opened on and closes when another is shown.
- The panel's Auxiliary views rows (`drawing_auxiliaries.rs`, after Cropped views) name each one
  ("Auxiliary view B", a Partial checkbox, Delete auxiliary view B, all on its one wrapped header
  line, so a whole view's rows are no taller than before partial views), the body and parent it is
  projected from, and
  where it stands (in projection; moved off and lettered; a warning callout when its parent is not
  on the sheet). Add an auxiliary view of the selected face takes the one flat face selected in the
  3D view (`selected_face` captures its `FaceAttachment` and outward normal from the shown body),
  disabled with the reason on hover (`FaceChoice`: none, several, not flat; or no letter left); a
  refusal of the transaction is a notice. A failing auxiliary view is an error callout with its
  remedy (`PartialFaceNotDrawn`: draw that body, or untick Partial).
- The panel's Cropped views rows (after Layout) name each cropped view with Remove the crop of the
  … view and its Left, Right, Bottom and Top side value fields (`length_row`, the view's model
  lengths, units and parameters, each one Change view crop); Crop (a combo of the drawn standard
  and section views not cropped yet) crops one to the lower left three quarters of its uncropped
  lines' box each way (`default_crop`, `CROP_SHARE`), where lines meet as for a new detail's
  circle, and Crop this view and Remove the crop of this view (`DrawingCrop`, `DrawingUncrop`,
  palette and Model menu) do the same for the picked view: refused with no view picked, on a detail
  (`DetailNotCropped`), when already cropped or when not cropped.
- Crop handles (`sheet_crops.rs`): the picked view, when cropped, shows its crop rectangle dashed in
  `accent_text` with a square handle on each corner and side (`CropHandle`, `HANDLE_SIZE` points,
  paper filled; the one hovered or dragged larger and filled in `accent_text`, so it never differs
  by colour alone). A side's handle is left out when that side is shorter than two targets on
  screen, so no side's target overlaps a corner's. Each handle is a `HANDLE_TARGET` (24 point)
  square, hit before any annotation, grip or view (`crop_handle_at`, the nearest within reach), and
  is a hover-only accessible node named for what it moves ("Top left corner of the crop of the top
  view: drag it to move it", `name_crop_handles`) that takes no click or drag from the canvas. A
  drag moves the handle's sides by the pointer's motion in the view's model lengths
  (`dragged_crop`), snapping to nothing, each side held at `MIN_CROP_SIZE` from the other
  (`apart_below`, `apart_above`: exactly usable after rounding) and within `MAX_DETAIL_EXTENT`;
  while held, `CropLimit::words` stand beside the pointer (`canvas_guidance::paint_beside_pointer`,
  a polite live region) and the drop posts them as a warning notice. While dragged, the view keeps
  where it stands and its lines are clipped to the dragged crop on the UI thread
  (`sheet_crops::previewed`, kept in `CropPreview` until the crop changes; `cropped_view` of the
  view's `measured()` lines, so the hidden lines are never redone), with `holds_nothing` beside the
  pointer when nothing is left; the drop is one Change view crop, the label the panel's fields use,
  and the view then takes the size of what it keeps as for a typed crop. A pick survives the view
  being worked out again (`ViewState::Working`), so the handles come back after each drop.
- `sheet_canvas.rs` paints the plan in theme tokens (paper `raised`, lines `text`, hidden lines
  and hatching `text_muted`, hidden dashed, cutting lines chained with thick ends; hatching broken
  round the plan's `value_gaps`, built once per frame), fitted to the
  space it is given whole: `zoom_delta` (pinch, Ctrl and scroll) zooms about the pointer
  (`SheetCamera::zoom_about`), the Zoom in, Zoom out and Fit buttons zoom about the middle, each
  zoom button disabled at its bound (`LEAST_ZOOM`, `MOST_ZOOM`) and followed by a muted percentage.
  The panel preview and the sheet view use the same `SheetCanvas` (camera, picked view, drag).
- A drag starting on a grip (`grip_at`, within `GRIP_REACH` points) moves it, anywhere else pans:
  a detail circle's rim (resizes, the radius growing by how much farther from the centre the
  pointer is than where it was pressed), the inside of a detail circle (moves its centre, in the
  parent's model lengths) or a view's box (the smallest one under the pointer). While it is held,
  the canvas lays out a copy of the drawing with the drag applied, so views, labels, cutting lines
  and circles move live; the drop is one `changing_drawing` (Move drawing view, Move detail
  circle, Resize detail circle, Change view crop). Escape during any drag puts it back
  (`SheetCanvas::let_go` first drops the drag, marking it cancelled so the rest of the gesture
  neither pans nor drops), the view or annotation staying picked. Hovered grips are outlined dashed (a circle drawn heavier) in
  `accent_text` with a grab or resize cursor; the picked view has a solid, heavier outline, so
  picked and hovered never differ by colour alone.
- Annotations (`sheet_tools.rs`): Add a dimension and Add a note (icon buttons beside the move
  buttons) and the commands Dimension the drawing and Add a note to the drawing
  (`DrawingsTool::start_tool`, refused with no drawing; in the Model menu and the palette) start a
  `SheetTool` on the shared canvas; a row under the toolbar says the next step and holds Stop
  adding. The dimension tool takes two `pick_line` clicks, edges or outlines (the picks and the line
  under the pointer drawn heavier in `accent_text`), checked with `dimension_from_picks` as they
  come (a refusal is a notice, the step kept), then previews the dimension at the pointer and places
  it on the next click or drop: one Add dimension change, the new one picked and the tool kept for
  the next. Re-attach (the panel) runs it with `replacing`, keeping the dimension's id, decimals and
  offset, and ends after one. The note tool takes a click for its place, focuses the Note text field
  under the toolbar, takes a click on an edge as its leader (elsewhere moves the note) and is placed
  by Place the note or Enter as one Add note change; its field is multi-line, Shift+Enter starting a
  new line (`note_text_edit`, shared with the panel's note editor). Escape steps the tool back, then
  ends it (`SheetCanvas::let_go`, also from the sheet view's Escape).
- A click without a tool picks the annotation under it before a view (`annotation_at`), shown with
  a solid outline round its bounds; a drag on one moves it (Move dimension, Move note); with it
  picked and the sheet focused the arrow keys and move buttons move it, and Delete or Backspace
  deletes it (Delete dimension, Delete note). Plain Delete is otherwise Delete selection's, so the
  app lets the focused canvas claim it before dispatching commands (`DrawingsTool::claim_delete`).
  Lost annotations are drawn dashed in `error`, the rest in `text`; values turn with their line.
- The panel's Annotations rows (after Layout) name each dimension ("Dimension 1: 40 horizontal
  distance in the front view", numbered by id plus one, so names never repeat) with Re-attach and
  Delete, an error callout saying what it lost, and Measures (direction, or radius and diameter;
  nothing to choose for a cylinder diameter, "⌀8 cylinder diameter"), Tolerance (a combo of No
  tolerance, Plus or minus, Deviations, Limits and, but on an angle, ISO 286 fit; then Deviation,
  Upper and Lower deviation value fields, or Fit and Grade combos and Show the deviations), Decimals
  and Value along (`text_offset`), with a muted line giving a fit's deviations at the size measured
  or a warning past the table; each note with Change the text (a field like Rename), Remove the
  leader and Delete, and a warning when its leader lost its edge; each centre mark or centreline
  ("Centre mark 3 of a circle in the top view") and callout ("Callout 4 of Hole 1 in the top view",
  its words on hover) with Delete and an error callout when lost. Angles take no tolerance in the
  panel, since its fields are lengths.
- Baseline and ordinate sets (`sheet_tools.rs`, `drawing_sets.rs`): Add baseline dimensions and
  Add ordinate dimensions (toolbar buttons and the commands `DrawingBaseline`, `DrawingOrdinate`,
  in the Model menu and the palette) start `SheetTool::Set`: a click on an edge is the origin
  (`set_point_at`), each next click on an edge of the same view a member (refused in words in
  another view, on a point already in the set, or past the most), and once a member is picked a
  click off every edge, a drop, Enter on the focused sheet (at the pointer when over the sheet)
  or Place the set in the tool row (at `default_set_place`) places it as one Add baseline
  dimensions or Add ordinate dimensions change, the new set picked and the tool kept for the next.
  Escape takes back the last member, then the origin, then ends the tool. The preview
  (`draft_set`) follows the pointer, its axis from `SetAxis::from_place`. The panel's rows
  (`drawing_sets::set_rows`, after the callouts) name each set ("Baseline dimensions 3: 2 points
  horizontal from an origin in the front view") with Add points to … (`SheetTool::extending`: the
  origin fixed, the new members appended by one Add points to a set of dimensions change on Enter
  or Add the points, which ends the tool) and Delete; Measures (Horizontal, Vertical) and Decimals;
  and one row per member with its value and Remove point … (disabled for the last one, which
  deleting the set replaces), an error callout per lost member and one for a lost origin.
- Centre marks and callouts (`sheet_tools.rs`): Add a centre mark or centreline and Add a callout
  to a hole (toolbar buttons and the commands of those names) start `SheetTool::Centre` (one click
  on a circle or a cylinder's outline adds one, refused in words on anything else or on what is
  already marked, the tool kept) and `SheetTool::Callout` (a click on an edge, checked with
  `callout_feature`, then a click where the text stands, previewed at the pointer). Add centre
  marks to this view (toolbar button and command `DrawingCentreMarks`) adds `new_centres` of the
  picked view in one Add centre marks change; it is refused without a picked view
  (`SheetRefusal::NoViewPicked`) and says so when nothing is left to mark. A picked centre mark is
  deleted like any annotation but never dragged or nudged (its move buttons say why).
- Keyboard: a click picks the view under it and focuses the sheet. The sheet's id is fixed
  (`SHEET` under its parent), not counted, so a tool row gaining a button (Add the points) keeps
  the focus on it. With the sheet focused and a
  view picked, the arrow keys move that view `NUDGE` (1 mm on the sheet; `FAR_NUDGE`, 10 mm, with
  Shift), each press one undoable change through `SheetPlan::moved` (so a top or side view keeps
  its alignment), and Escape lets the view go; with none picked the arrow keys pan. The sheet holds
  arrows (and Escape while a view is picked) through a focus lock filter. The toolbar's Move the
  picked view left, right, up and down buttons move it `FAR_NUDGE` per click, the single-pointer
  way to move a view without dragging (WCAG 2.5.7); they are disabled with the reason when no view
  is picked or the picked one cannot move that way.
- Reset position: the sheet's context menu on a view (disabled with a reason when it is not placed)
  and the panel's Layout rows (one per placed view, "Reset the position of …") remove its position
  in one change; the Layout section otherwise says every view is laid out automatically.
- The sheet in the view (`DrawingsTool::sheet_in_view`, `show_in_view`) is an opaque `egui::Area`
  over the viewport's rect, like Home: Back to the 3D view, the drawing's name and the zoom
  buttons above the canvas, which takes the rest. While it is shown the start card stays away
  (`ViewportState::cover`), the 3D view takes no keys, the panel replaces its preview with a note
  and Show the sheet in this panel, and the canvas is focused once. Escape (no dialog, no text
  field) first puts back a drag, then lets a picked view go, then shows the model again; so do the command, both buttons,
  closing the panel and editing a sketch.
- The panel's Revisions rows (after Annotations, `drawing_revisions.rs`) list the revisions newest
  first like the table ("Revision B, 2026-12-14: Bore widened (approved by …)") with Change
  revision … and Delete revision … (one Delete revision change). Add a revision (disabled at
  `MAX_REVISIONS` with the reason on hover) and Change open a draft under the row: Revision,
  Description, Date and Approved by fields (a new one marked by `new_revision` and dated today,
  `YYYY-MM-DD` in the system time zone, its Description focused; a changed one its Revision), kept
  by Enter in any field or Add the revision / Keep the revision's new text as one Add revision or
  Change revision change, dropped by Escape or the close button. A refused draft stays open with
  the refusal in a notice; a draft closes when another drawing is shown or its revision changes
  under it (an undo).
- Rename opens a name field focused with the name selected (once the click's release has passed,
  since egui drops focus then); a refused name is said in a notice and stays in the field to be
  corrected. New drawing is disabled at `MAX_DRAWINGS` with the refusal on hover, and the empty
  Section views and Detail views lines are muted.
- Export goes through `FileCommand::ExportSheet` with a `SheetJob` (plan plus each view's
  outcome), `Purpose::Sheet`, the drawing folder and the ordinary output confirmation, written on
  the file worker. The picker proposes the drawing's name in the format the last sheet was written
  in (`app-files.md`, Export memory), and the format written is the picked name's extension.
