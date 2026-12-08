---
paths:
  - "crates/caditor-sketch/**"
---

# Sketches

## Entities

- A sketch lies on a `Plane`; curves refer to points by `EntityId`. The origin and two axes have
  reserved IDs (`EntityId::REFERENCES`) the counter never reaches; stored IDs stay below
  `FIRST_UNSTORABLE_ID`. Reference geometry never moves and cannot be removed or changed. A counter
  near it (loading an entity at or just below the last storable id) names only what is left: every
  adder product code can reach refuses with `IdsExhausted` before handing out an id, leaving the
  sketch as it was. The entity adders are `try_add_point`, `try_add_line` and the other `try_add_*`,
  each checking room for all the ids it takes (a line three) before adding any; `add_constraint`,
  `add_text`, `add_parametric_gear` and the operations (trim, fillet, offset, mirror, patterns,
  paste, gears and the rest) refuse the same way, the operations through their `Edit` variant.
  `insert_entity`, `insert_constraint`, `insert_text` and `insert_gear` refuse a reference id as
  `ReservedId` and the rest of the unstorable range as `IdsExhausted`, so the document's
  `add_sketch_*` builder methods, which count from the sketch's `next_id` like its parameter and
  feature IDs, are refused in the same words when the transaction is applied, changing nothing.
  The infallible `add_point`, `add_line` and the other `add_*` entity adders exist only for tests
  (`cfg(test)` and the `test-support` feature, which other crates enable in `[dev-dependencies]` and
  `caditor-checks` for its generators): they count into the unstorable range, harmless on the fresh
  sketches tests build, and a product build without the feature does not compile a call to them.
  `Sketch::with_point` builds a fresh sketch holding one point, which cannot run out.
- Construction (`Sketch::set_construction`): any curve, never a point; a set beside the entities,
  part of `same_geometry`. It solves, snaps and takes constraints like any curve, but
  `solid::profile_curves` leaves it out, so it neither splits regions nor changes their keys. It can
  be a revolve axis.
- Inactive constraints (`Sketch::set_active`): a set of `ConstraintId`s beside the constraints, part
  of `same_content`. The solver, `Sketch::evaluate`, the joint classes, `restating` and
  `contradicting` read `active_constraints()` only, so an inactive one holds nothing, never
  conflicts or counts as redundant, and a new one is not refused for restating it. Mirror, the
  patterns, extend and the sketch fillet ask what holds through `active_constraints_using` (an
  inactive `Symmetric`, `Coincident`, `Midpoint` or `Fix` counts for nothing there; the fillet's
  `merge_point` drops a moved constraint only as a duplicate of an active one). An inactive
  dimension is a reference: its displayed value is `Sketch::measured`.
  Removing a constraint forgets the flag and label offset; whatever takes a kept constraint out and
  puts it back carries both (`detach_constraint`, `attach_constraint`, `DetachedConstraint`):
  trim, split and break via `restructure` and `move_constraints`, which re-attaches a constraint
  moved to the far piece under its own `ConstraintId` (a parameter owned by a dimension keeps its
  owner), and the fillet and chamfer when merging the corner's second point into the kept one.
- Label offset (`Sketch::set_label_offset`): a map beside the constraints, part of `same_content`
  so moving a label is undoable. Millimetres along and across a frame the app derives from the
  measured geometry (`annotation_layout::label_frame`), so the label follows the geometry. Only
  dimensions take one (`NotADimension`), finite only; removing the constraint forgets it.
- `annotation.rs` (public `caditor_sketch::annotation`) is the unit-free dimension layout shared by
  the canvas (`app-sketching.md`, screen points) and drawing export (`file-import-export.md`,
  drawing units): `measured` (`Measured` over `LineSpan`s), `lanes` (linear dimensions along one
  line on one side whose spans overlap, shortest nearest, sides from `away_from` the sketch's
  middle) and `Obstacles` (label `Footprint`s in a grid of caller-chosen cell size, each overlap
  counted once, plus their `bounds`). Thinning thresholds stay with the canvas. It also holds the
  ISO 129-1 pieces drawing dimensions on sheets share with sketch export (`drawings.md`):
  `arrowhead`, `extension_line` with its gap and overshoot, the value's lift, `readable_angle`,
  `SpanLayout` (arrows outside pointing in on a span too short for them, the value beyond one on a
  span too short for it, `SpanEnd` picking the end, along a line or an arc) with `arrow_fits`, and
  the diameter, degree and radius signs, all in multiples of the text height.
- Projected geometry (`Sketch::set_projected`, a set beside the entities, part of `same_geometry`)
  is a curve and its points, or a lone point, whose position the document supplies. The solver holds
  it fixed like the origin (`PointHandle::Fixed`, a circle's `RadiusHandle::Fixed`): no freedom,
  reads as fully constrained, and a `SolveMemo` is recalled only under the fixed values it was made
  with. A projected edge cut into pieces upstream stays this one curve while the pieces join end to
  end (`document.md`); recompute never makes it several curves, so a constraint on it is kept or the
  sketch fails in words, never losing one silently. Only the user's Project both pieces
  (`ProjectedPieces`, `document.md`) adds a curve per piece, keeping this one on the first. A
  constraint on projected or reference geometry alone is `OnlyReference` when added
  (`add_constraint`, `check_constraint`); one inserted under its ID (`insert_constraint`: undo,
  journal replay, loading) is refused only on reference geometry alone, since projecting a curve
  after constraining its points leaves a kept constraint on projected geometry and undoing its
  removal must restore it. Trim, extend and the sketch fillet refuse it (`Projected`); it still
  cuts, offsets, mirrors and takes constraints. It is profile geometry unless made construction.
- `Sketch::open_ends`: end points of profile curves joined to nothing (their class of points,
  shared or `Coincident`, holds no other curve end and lies on no other profile curve by
  `Coincident` or `Midpoint`). Recompute keeps them in `SketchResult::open_ends`, computed on the
  worker with each solve.
- `Sketch::points_beyond_curves`: points an active `Coincident` holds on a line or arc (not
  construction, not an axis) past its drawn ends by more than `BEYOND_TOLERANCE`. The solver
  deliberately holds a point to the whole line or circle (`Form::OnLine`, the circle form), since
  snapping to an extension relies on it. Recompute keeps them in `SketchResult::beyond` so the app
  says so rather than bounding the solve.
- `Sketch::free_points`: points no curve uses (a constraint using one does not count), in one pass.
- `Sketch::layout_points`: the free points plus every point whose only users are layout rays ending
  at it. A ray is a construction line, not projected, tied by an active `Equal` or `Angle` to
  another construction line from the same start (`layout_rays`), which is how a circular pattern
  holds its copies; the hub where rays start is used as a start, so it is never a layout point.
  Holes drill and point patterns copy at these, so a circular pattern of points is a bolt circle. A
  generic "points only construction curves use" rule was rejected: a hole's From an edge and
  Concentric placements project construction lines and circles whose loose points must not drill.
- `Ellipse`: centre point, major-axis end point and a minor radius (finite, above zero,
  `InvalidMinorRadius`); `EllipticalArc` adds start and end points, counter-clockwise
  (`Role::Elliptic`). `Sketch::ellipse` gives the `EllipseGeometry`, parameter the angle of
  `centre + major cos t + minor sin t`, minor axis a quarter turn counter-clockwise from the major.
  Nothing keeps minor below major; exports take the longer as major.
- `Spline` is its points and a `SplineKind`: `Control`, `Fit` (passes through them, with a
  `FitSpacing`) or `Conic` (start, apex, end and a rho); control and fit are open or `closed`. New
  fit splines are `FitSpacing::Centripetal` (`SplineKind::fit`); `Even` (even parameter steps) is
  kept so stored sketches read back unchanged, and `Sketch::respace_fit_spline` converts one
  keeping its points. `Sketch::spline` gives any kind as a clamped `BSpline`
  (`sketch::spline_through`), so drawing, intersections, profiles and exports ignore the kind.
  - A closed spline is periodic (`Entity::spline_ends` is none: no open ends, joins nothing at an
    end) and needs three points (`TooFewClosedPoints`; more above degree three, below).
  - A piece (`SplineKind::Piece { lead, trail }`, named "Spline") is an open cubic control spline
    whose inner spans are uniform and whose first and last spans are `lead` and `trail` times as
    long (`curve::piece_knots`): what trim and extend leave of a control spline, so the curve keeps
    its shape exactly. At least `MIN_PIECE_POINTS` (`TooFewPiecePoints`), spans finite and above
    zero (`InvalidEndSpans`) and its knots apart (`CollapsingKnotSpans`, below); `same_form`
    compares the spans, which nothing solves.
  - Knotted (`SplineKind::Knotted { spans, closed }`) is a cubic control spline whose spans between
    knots are the given widths (relative, summing to one when made by the sketch): what knot
    insertion leaves, since no other kind holds a knot where the old ones are not uniform. The spans
    are at least two, finite and above zero (`InvalidKnotSpans`), and their knots stay apart
    (`CollapsingKnotSpans`, below). Open (named "Spline", saved as
    `spline_knots`) it has three fewer spans than points (`KnotSpanCount`) and `curve::span_knots`
    builds the knots; closed (named "Closed spline", saved as `closed_spline_knots`) it is periodic
    like a closed control spline, one span per point (`LoopedKnotSpanCount`), span `i` starting at
    control point `i`, at least three points, and `curve::looped_knots` builds the periodic knots
    that `BSpline::looped`, the solver and trim (`Knotted::periodic`) share. `same_form` compares
    the spans, nothing solves them. `SplineKind` is not `Copy` because of it, so
    `Entity::spline_kind` returns a clone. Trim and extend read the result as a `Piece` when its
    inner spans are all equal (always with up to six points), else as a `Knotted` of the spans of
    the part's knots (`Part::kind`).
  - Graded (`SplineKind::Graded { degree, spans, closed }`, named "Spline" open and "Closed spline"
    closed, saved as `spline_degree` and `closed_spline_degree`) is a control spline of a chosen
    degree, `MIN_DEGREE` to `MAX_DEGREE` (25, the kernel's `MAX_SPLINE_DEGREE`, held equal by a
    check in `caditor-checks`; `InvalidDegree`), each span finite and above zero
    (`InvalidGradedSpans`) and its knots apart (`CollapsingKnotSpans`). Open, it has one span between knots per control point beyond its degree
    (`GradedSpanCount`) and `curve::graded_knots` builds the clamped knots that `BSpline::graded`
    and the solver share. Closed, it is periodic like a closed control spline, one span per point
    (`LoopedKnotSpanCount`), and `curve::looped_knots(degree, spans)` builds the periodic knots
    that `BSpline::looped`, the solver (`periodic_handle`) and trim (`Knotted::periodic`) share
    with the closed `Knotted`, its cubic counterpart. A closed spline of degree three is
    never a `Graded`: it is `Control { closed: true }` or a closed `Knotted`. A closed spline
    needs `SplineKind::fewest_looped_points(degree)` points, three up to degree three and one more
    than the degree above it, so no point is wrapped onto itself within a span (a legacy closed
    cubic may have three), and `most_looped_degree(points)` is the highest degree its points carry
    (`TooFewClosedPoints`). It holds only what the cubic kinds cannot: `SplineKind::graded(degree,
    points)` gives `OPEN` for the degree a plain control spline of that many points already has
    (`min(3, points - 1)`) and `graded_loop(degree, points)` gives `Control { closed: true }` for
    degree three, so a curve has one form, and uniform spans otherwise. Trim, extend, split, break
    and point insertion carry the degree through the same blossoming and Boehm insertion
    (`Part::kind` reads a part of another degree as `Graded`, or `OPEN` when it is the plain one;
    a closed spline trimmed opens into an open one of its degree; `Plan::looped` inserts round the
    loop at the degree, moving the `degree - 1` points before the new one). A degree-one spline is
    a polyline (a closed one a polygon) and refuses `Curvature`. `SplineKind::drawn(degree,
    points)` and `drawn_loop(degree, points)` are the kinds the spline tool draws at a chosen
    degree: the degree clamped to the range and to what the points carry (`points - 1`; for a
    closed one `most_looped_degree`), so a spline drawn at a degree its points cannot carry is the
    one they can (never a `Graded` with too few points). `degree_of` gives a closed control or
    knotted spline three; only a closed fit spline has no degree.
  - Knots apart (`SplineKind::knots_stay_apart(points)`, `CollapsingKnotSpans`): a knotted or
    graded spline's spans, or a piece's end spans over its inner spans of one, are refused when the knots built from them do not rise strictly, every running
    sum of the spans over their total above the one before and, on a closed spline, every knot
    shifted by whole turns above the one before. Spans far apart in length (1.0 then 1e-17, or
    5.7e192 beside 9e-111) lose the short ones in the sums, spans near f64's largest run the total
    to infinity, and a short first span of a closed spline vanishes when shifted by a turn
    (`1 + 1e-17 == 1`). A piece's `lead` of 1e300 over inner spans of one, or a `trail` of 1e-17,
    puts its inner knots on one value or on the end; its check needs the point count, which sets how
    many inner spans there are (a spline with fewer than `MIN_PIECE_POINTS` has its own refusal).
    `curve::graded_knots`, `curve::looped_knots` and `curve::piece_knots` refuse such knots
    themselves, so `BSpline`, `SplineKind::looped` (point insertion), trim's `Part::kind` and the
    solver (`add_splines`, for a spline `add_spline_of` placed unchecked) refuse them too, never
    building a curve on collapsed knots. Nothing caditor makes is refused: control points inserted
    again and again at one spot narrow a span to about 1e-19 of the spline near an end and a few
    ulps of its position elsewhere, and those knots still rise
    (`points_added_again_and_again_at_one_spot_leave_spans_a_sketch_holds`). Loading respaces
    such spans (`file-format.md`) with `SplineKind::with_spans_apart`: each span raised to
    `SHORTEST_RESPACED_SPAN` (1e-12) of the longest and the spans summed to one, or even spans if
    that still collapses; spans already apart, or not each finite and above zero, are kept for the
    usual refusal. A piece's `lead` and `trail` are each held within 1e-12 to 1e12 of an inner span
    (`SHORTEST_RESPACED_SPAN`), or set to one if that still collapses. Trim's `Part::kind` leaves a
    piece only when its knots rise.
  - A conic has exactly three points (`ConicPoints`) and rho within `MIN_RHO..=MAX_RHO`
    (`InvalidRho`): a rational quadratic with middle weight `rho / (1 - rho)`, passing the point
    rho of the way from the chord's middle to the apex (below 0.5 ellipse, 0.5 parabola, above
    hyperbola). `same_structure` compares the form, not rho, which changes like a radius.
  - Control, conic and even fit splines are affine-invariant, centripetal fit splines
    similarity-invariant: mirror, patterns, copies and uniform scaling keep the kind; only a
    non-uniform map (oblique projection, skewed DXF block) bends a centripetal spline between its
    mapped points.
  - Tangent handles (`handle.rs`): `Constraint::SplineHandle { spline, line }` ("Tangent handle")
    gives a fit point of a fit spline, open or closed, a handle, a line with one end on that fit
    point (the anchor) and the other free. The curve is no longer the kind applied to its points
    alone: `Sketch::spline` reads the active handles (`spline_handles`, the lowest constraint id per
    fit point, sorted by index) and interpolates with a derivative row per handle (`HandledLayout`:
    the base `FitLayout` parameters, each handled one repeated, knots averaged over that sequence,
    degree `min(3, rows - 1)`, solved densely with partial pivoting), so the curve passes every fit
    point and `arm(i) * C'(u_i)` equals the handle's vector, `arm` a third of the mean parameter gap
    beside the point (one gap at an end). A closed spline's layout is periodic: the closed
    `FitLayout` parameters, cubic, each knot the mean of the three looped sites around it
    (`looped_averaged_knots`, a knot within `SEAM_SNAP` of a whole turn put on it, since a sliver
    span at the seam ruins the derivatives there), the knot window chosen so one period covers [0,
    1] with `rows + 3 + 1` wrapped control points (`width`, `wrapped`), the weights folded round the
    loop into one control point per row; the curve is that periodic spline clamped at 0 and 1
    (`BSpline::periodic_clamped`, which inserts each end to multiplicity 3 wherever the knots fall),
    so it stays C2 all round, the seam and handled points included, and gaps wrap past the seam in
    `arm`. Two fit points with both end handles are the cubic Bézier whose inner control points are
    the start handle's end and the end point minus the end handle. An inactive handle shapes
    nothing. Direction and pull are both the line's, so it takes Horizontal, Angle, Parallel, a
    length and drags like any line. `check_constraint` refuses a spline that is not a fit spline
    (`WrongKind`), a line joined to none or both of its points (`NotJoined`), and a second handle at
    one point (`AlreadyHandled`, add only; loading keeps it, shaping nothing).
    `add_spline_handle(spline, point)` adds a construction line along the curve as it is
    (`spline_handle_reach`; `NotAFitPoint`, `NoTangent`) and the constraint. Mirror and the patterns
    copy a handle whose spline and line are both copied (`copy_handles`), exact since the
    interpolation is similarity-invariant; trim, split and break turn a handle whose anchor lies on
    a kept piece clear of the cuts (which become new end points) into a `Tangent` to that piece, the
    anchor held on it, and drop the rest, opening a closed spline across its seam included.
- Text (`text.rs`, `Sketch::texts`): a map of `Text` beside the entities, keyed by `EntityId`s from
  the same counter (`check_new_id` refuses one an entity, text or constraint holds), part of
  `same_geometry` and `heap_size`. A `Text` is its anchor (a point entity: `NotAPoint`,
  `MissingEntity`), its content (lines separated by `LINE_BREAK`, not blank, at most
  `MAX_TEXT_CHARS` counting the breaks, no other control characters: `InvalidText`), a height and an
  angle as `Expression`s (length, and angle in degrees from the sketch's x axis), bold and italic,
  and a `TextAlign` (`Left`, `Centre` or `Right`, left by default). The anchor is the start, middle
  or end of the first line's baseline by that alignment, and each following line is set below it,
  aligned about the same vertical through the anchor (`lettering.md`). The anchor counts as a use,
  so it cannot be removed while the text stands (`InUse`), and it is neither a free point nor a
  layout point (holes never drill at it). `add_text`, `insert_text` (explicit id), `remove_text` and
  `replace_text` (value only; a changed anchor is `ChangesStructure`). The text holds no constraint
  and adds no freedom: the anchor is an ordinary point, constrained and dimensioned like any other.
  - `Sketch::evaluate` works out each text's `TextSize` (`Text::size`: height above zero and at most
    `MAX_LENGTH`, angle finite; else `SketchError::Text` naming it), the solve writes them into the
    solved geometry (`set_text_sizes`, like a conic's rho), and `Sketch::text_size` gives them, or
    the literal value for an unsolved definition. Parameters a text uses count in `parameters` and
    `uses_parameter`.
  - The letters are not entities: the document lays them out (`document.md`) and names each
    letter curve `letter_curve(text, letter, segment)`, an id at or above `FIRST_UNSTORABLE_ID`
    holding 39 bits of the text's id, 11 of the letter's position in the string and 12 of the
    segment, so letters before an edit keep their curve names. A gear curve (below) has the next bit
    set too, which `text_of_letter_curve` tells apart. `Sketch::text_of_letter_curve` and
    `entity_label` ("Text 5") read one back for error messages.
  - The top bit of the text's 39 is kept for body edges: `body_edge_curve` folds an edge name's
    digest into the 61 bits below it (`is_body_edge_curve` tells one apart, `entity_label` says
    "Body edge"), and `letter_curve` gives no curve for a text whose kept bits reach it, so the two
    never share an id. The document cuts a sketch's regions by the edges of the face it lies on
    under these ids (`document.md`).
  - Copy and paste carry a selected text with a copy of its anchor (`SketchClip::text_count`; the
    clipboard writes it as a `text` entity record and carries its parameters like a dimension's).
    Trim, mirror and the patterns leave texts alone; one whose anchor a trim would remove makes the
    trim refuse it as in use.
- Gear (`gear/stored.rs`, `Sketch::gears`): a map of `Gear` beside the entities and texts, keyed by
  `EntityId`s from the same counter, part of `same_geometry` and `heap_size`. A `Gear` is its
  centre (a point entity: `NotAPoint`, `MissingEntity`) and eight `Expression`s: module (length),
  teeth, pressure angle (degrees), profile shift (in modules), root fillet (length), bore diameter
  (length, 0 for none), backlash (length, 0 for none) and turn (degrees about the centre). Like a text, the centre counts as a use
  (`InUse`), is neither a free point nor a layout point, and the gear holds no constraint of its
  own. `add_parametric_gear`, `insert_gear`, `remove_gear`, `replace_gear` (a changed centre or
  driver is `ChangesStructure`), `gears_using`, and `add_stored_gear` for a `GearCentre` as the
  free-geometry gear takes it.
  - A meshing gear (`Gear::meshed`, `Gear::meshing`: a `Meshing` of the `driver` gear's id and a
    `direction` expression, degrees from the sketch's x axis) is the partner of a pair, stored
    with only what is its own: teeth, bore and direction (`Gear::expressions` lists just those
    three, so parameters, inlining and `uses` see no more). Its module, pressure angle, root
    fillet and backlash are the driver's, its profile shift the opposite, its turn the driver's by the tooth
    ratio and its centre the standard distance `m (z1 + z2) / 2` from the driver's along the
    direction (`GearPair`, below); the six followed fields hold zeros nothing reads. The driver
    must be a gear that does not itself mesh (`WrongKind`), another gear with its own centre
    (`SameEntity`), and standing (`MissingEntity`); `remove_gear` refuses a driver with partners
    (`InUse`, `partners_of`), so the document removes partners first (`document.md`).
  - A sprocket is a `Gear` too (`Gear::sprocket`, `Gear::is_sprocket`: `chain` holds the
    `ChainSize`, and `Gear::expressions` lists just teeth, bore and turn, the module, pressure
    angle, profile shift, root fillet and backlash holding zeros nothing reads). The chain is a designation of
    the ISO 606 table, not an expression, so a parameter cannot change it. A sprocket never meshes
    and is never a driver (`WrongKind`), `replace_gear` refuses turning a sprocket into a spur gear
    or back (`ChangesStructure`) while the chain may change, and `entity_label` calls it "Sprocket
    5".
  - Copy and paste leave a meshing gear out (a link to the driver cannot cross the clipboard); a
    driver is copied alone as a free gear, and a sprocket is copied with its chain.
  - `Sketch::evaluate` works out each gear's `GearValues` (`Gear::values`: a `GearShape`, a
    `SpurGear` or a `Sprocket`, and a turn; the teeth must come out a whole number, else
    `GearValueError::TeethNotWhole`, and `SpurGear::check` or `Sprocket::check` must pass, so the
    refusals of `GearError` reach the user in the gear's words as `SketchError::Gear` naming it),
    the solve writes them into the solved geometry (`set_gear_values`), and `Sketch::gear_values`
    gives them or the literal ones for an unsolved definition. `Sketch::toothed_outline` turns them
    into a `ToothedOutline` (a `GearOutline` or a `SprocketOutline`) about the solved centre;
    `gear_outline` gives a spur gear's alone.
    The free gears are worked out first and each meshing gear from its driver's values
    (`Gear::meshed_values`, a partner that cannot be cut refused as `GearError::Partner` inside
    `GearValueError::Build`); its `GearValues::placement` (`MeshPlacement`: driver, distance,
    direction) is `None` for a free gear.
  - The centre distance is a number known before the solve (it depends on parameters, never on
    the geometry), so the solver holds it itself instead of through a derived dimension the
    sketch could not state: `System::add_meshes` adds, per meshing gear, two ownerless
    `Form::Offset` equations (the partner's centre `distance` from the driver's along the
    direction, and `0` along its normal), the way structural equations such as an arc's end on its
    circle have no constraint to blame. The partner's centre is a point like any other (the stored
    position is only where the solve starts), is fully determined by them, and counts in the
    freedom (a free driver leaves its two, a pair's remaining freedom is the driver's); a user
    constraint that fights the mesh is named as the conflict, never the mesh. The solve memo's key
    includes the placements of the meshes touching a component, so a recalled solve is never used
    after the module changes.
  - The gear's curves are not entities: the document takes the outline's pieces
    (`ToothedOutline::named_pieces`) and names each `gear_curve(gear, tooth, segment)`, an id at or
    above `FIRST_UNSTORABLE_ID` holding 39 bits of the gear's id, 11 of the tooth (`BORE_TOOTH` for
    the bore) and 12 of the segment. A tooth's segments are 0 tip arc, 1 to 3 the upper flank,
    radial line and fillet (those the shape has), 4 the root arc to the next tooth, and 5 to 7 the
    lower fillet, line and flank, so more or fewer teeth add or remove whole teeth's names and every
    other tooth keeps its curves' names. A sprocket's gap is its tooth and it has four segments
    (`SprocketOutline::named_pieces`): 0 lower flank, 1 seat, 2 upper flank, 3 tip arc to the next
    gap.
    The pitch, base, root and tip circles are construction and take no name.
    `Sketch::gear_of_curve` and `entity_label` ("Gear 5") read one back.
  - Copy and paste carry a selected gear with a copy of its centre (`SketchClip::gear_count`, a
    `gear` entity record on the clipboard with its parameters carried like a text's). Trim, mirror
    and the patterns leave gears alone.
- `insert_entity` and `insert_constraint` take explicit IDs and check references, for loading.
- Uses of each entity are counted incrementally, so refusing to remove a used one never scans the
  sketch. The sketch never cascades a removal; the document's `remove_sketch_items` expands a
  deletion into its users first (`document.md`). An edit asking about many points at once (which
  fit points of a trimmed spline stay held, which released points `drop_unused` removes with their
  constraints) gathers the points on entities and in constraints in one pass
  (`points_on_entities`, `constrained_entities`, `constraints_using_each`) instead of scanning the
  sketch per point, which cost the fit points times the sketch's size on a long fit spline.

## Constraints

- Stable `ConstraintId`s; dimensions hold `Expression`s. A dimension is a magnitude: never negative,
  the side coming from the drawn geometry. `add_constraint` refuses a literal that could never hold
  (`SketchError::DimensionValue`); loading and undo go through `insert_constraint` and stay lenient;
  a parameter-driven value turning negative fails that dimension at solve with its own message.
  `Sketch::measured` gives the drawn value: new dimensions start from it and unreadable stored ones
  fall back to it.
- `check_constraint` refuses constraints that do not fit the entity kinds; the UI asks before
  offering one. `restating` and `contradicting` (`relation.rs`) find the existing constraint a new
  one repeats (same kind on the same items; a level line equals `HorizontalPoints` on its ends; a
  radius and a diameter of one circle) or cannot hold with (level against upright, whether stated
  on a line or on points at its ends; parallel against perpendicular). The sketch still accepts
  both, since stored files may hold them. `Sketch::relations` indexes active constraints by
  subject (and those opposed pairs) in ordered maps, so a candidate check is a lookup.
- `Distance`: between two lines, both ends of the second at the distance from the first (implies
  parallel). Between circles or arcs, the gap between their full circles, apart or one within the
  other as drawn (`Form::CircleGap`, tangency offset by the value, zero is tangent); line to
  circle or arc, the gap on the side the centre lies (`Form::LineGap`). A gap of crossing curves
  measures zero. Point to spline: square to the spline from its closest point
  (`Sketch::closest_on_curve`, Newton on the parameter). Spline to line, circle or arc: the gap
  where the spline bulges toward it on its drawn side, the spline touching the curve offset by
  the value (`Sketch::spline_gap` gives the two points, the distance's stationary point as the
  solver's start), so a crossing spline keeps a bulge rather than measuring zero.
- `Angle` measures from the first line's direction (reversed when `reversed`, which the UI sets so
  a chain's corner is measured inside it) to the second's. It also takes a line and an arc or
  elliptical arc sharing an end (directly, by `Coincident`, or the arc's end on the line; else
  `NotJoined`), the arc's direction being its tangent leaving the joint (`Sketch::angle_direction`,
  `angle_vertex`); trim, extend, fillet and split drop such an angle on an arc they reshape
  (`keeps_sweep`). A line and a spline sharing one of its ends (`joined_ends`) take it too, the
  spline's direction its tangent leaving that end (`Sketch::spline_leaving`); a spline trimmed or
  split drops it where the joint is removed and keeps it where the joint stays, as a `Tangent`
  (`spline_fates`).
- `HorizontalDistance` and `VerticalDistance` take two points, a point or circle and a line, or two
  circles or arcs (never two lines: `NotApplicable`). A circle or arc counts as its centre, a line
  as where it crosses the axis-parallel through the other item (`Sketch::axis_offset_ends` gives
  the two measured points for `measured`, canvas and export). The solver holds the other item,
  moved by the value along the axis on its drawn side, on the line (`Form::LineOffset`, a signed
  distance, finite when the line turns level). A line along the measuring axis is `RunsAlong`.
- `AxisDiameter { point, axis }`: a point's distance from a line held as the diameter across it, as
  a lathe drawing dimensions a revolved profile. Value and `Sketch::measured` are twice the
  distance; the solver holds half on the drawn side (`Form::LineDistance`); it restates a
  `Distance` between the same point and line. The point must not be the line's own; the reference
  axes are lines like any other.
- `Perpendicular` between a line and a circle or arc puts the centre on the line (`Form::OnLine`);
  between lines it is the right angle.
- `ArcLength` and `Sweep` take an arc, never a circle: sweep is the angle from the radius to the
  start to the radius to the end (`Form::Angle`, so any sweep below a full turn holds without
  flipping), length the start radius times that counter-clockwise sweep (`Form::ArcLength`). Sweep
  strictly between 0° and 360°, length above zero (`DimensionError`). The app offers them from the
  Distance and Angle tools with one arc selected.
- `Tangent` between splines sharing an end (joined directly or by `Coincident`) holds the first
  legs at the joint parallel; sharing none, they touch somewhere along both at a parameter on each
  (`sketch-solver.md`).
- `Curvature(a, b)`: a spline's curvature at one end equals that of the line, arc, circle or spline
  (end to end) its end lies on. Curvature only; the app adds `Tangent`. A two-control-point spline
  is straight (`WrongKind`), as is a pair sharing no end.
- `Equal`: lines and splines to one length (any mix with at least one spline; spline length is a
  five-point Gauss–Legendre sum per knot span, `BSpline::length`, the rule the solver
  differentiates), circles and arcs to one radius, ellipses and elliptical arcs to both radii (only
  the minor when they share centre and axis point).
- Ellipses take: `Coincident` with a point (on the whole ellipse, never one of its own points);
  `Concentric` with circles, arcs, ellipses, points; `Horizontal`/`Vertical` (major axis, same as
  `HorizontalPoints` on centre and axis point, so `restating` finds either); `Tangent` with a line,
  circle, arc, spline or ellipse (at a shared point if they have one, a spline at one of its ends,
  anywhere along both otherwise, `sketch-solver.md`); `Equal` with an ellipse; `Angle` with a line
  (an elliptical arc sharing an end); `Midpoint` (elliptical arc only); `OnMinorAxis` with a point
  (on the line through the centre square to the major axis; never its own points); `Distance` from
  a point (square from the closest point, `Sketch::closest_on_ellipse`), a line (gap where the
  ellipse reaches toward it on the centre's side; zero when crossing), a circle or arc (gap at the
  stationary point of the distance from the circle's centre whose gap is smallest), a spline or
  ellipse (gap where they come closest, zero when crossing; `Sketch::ellipse_gap` gives the two
  points on the whole ellipse); `MajorRadius`/`MinorRadius` (above zero; the major restates a
  `Distance` between centre and axis point). Every other constraint, `Radius` included, refuses
  them.
- `Rho { conic, value }`: dimension of a conic's rho (`Dimension::NONE`, a plain number within
  `MIN_RHO..=MAX_RHO`, `DimensionError::RhoOutOfRange`). Adds no equation and no degree of freedom;
  the solver shapes the conic with the evaluated value (`System::rhos`) and writes it into the
  solved geometry, so a parameter drives the shape. `Sketch::measured` gives it. Projected conics
  refuse it (`OnlyReference`).
- Point targets (`target.rs`, `PointTarget`): a sketch point, the middle of a line, arc or
  elliptical arc, the crossing of two curves (lines, axes, circles, arcs, ellipses, splines), the
  centre of corners or sides (`Centroid`, the mean of its members, a point at itself and a line or
  arc at its middle), a quadrant of a circle or of an arc's whole circle (`Quadrant`) and an end of
  an ellipse's axes (`EllipseEnd`). `HorizontalPoints` and `VerticalPoints` hold a point level or
  upright with one (a sketch point is the two-point form every older use writes);
  `OnDirection { point, through, line, square }` holds it on the line through one along a line or
  square to it (the perpendicular bisector when `through` is that line's middle);
  `Centroid { point, corners }` holds it at that centre (`corners` lists points, lines and arcs; an
  odd outline with an arc lists its pieces). `check_target` refuses a wrong kind, a repeated entity
  or the held point itself (`SameEntity`) and fewer than two members (`TooFewCorners`);
  `Constraint::entities` lists each entity once. `target_places` gives where a target lies (both
  crossings of a line and a circle), `target_position` the one a constraint means: the place it
  misses least, the nearest the held point among ties. A crossing takes a line as its whole line and
  an arc as its whole circle, as the solver's forms do, with a spline or ellipse too; two curves
  that only touch (a spline's tip resting on the other within tolerance,
  `intersect::spline_touching`) give their closest approach, so a solved touch is found again. Two
  lines on one line or two circles on one circle (`shared_carrier`, as a solve leaves concentric
  circles a point is held level with the crossing of) cross everywhere along it, so
  `target_position` takes the place on it the constraint misses least (`level_places`), the solve's
  own result. Two lines sharing an end and not on one line cross at that end (`joint_of_crossing`),
  which the solver holds as that point. The middle of an arc whose ends meet within rounding is opposite its start, as for a
  full turn. `describe_target` names it in words ("the crossing of Line 1 and Circle 2"), so
  `describe` reads "Horizontal Point 5 and the midpoint of Line 1", "Perpendicular bisector of Line
  1 at Point 5", "Centre of Point 1, Point 2 and Point 3 at Point 7". `restating` compares targets
  with a crossing's curves and the corners in order, and a target that is a sketch point keeps the
  two-point subject. Trim, extend, split and the sketch fillet drop a constraint tracking a middle
  of a curve they reshape (`follows_a_middle` in `keeps_length` and `keeps_sweep`); a `Midpoint` is
  relaxed instead (`Editing operations`).
- `Midpoint { point, curve }` takes a line, arc or elliptical arc, never a circle or whole ellipse.
  On an arc it is two single-branch equations (`Form::OnBisector`, on the chord's perpendicular
  bisector; `Form::ArcBulge`, signed distance from the centre across the chord equals the radius on
  the side a counter-clockwise arc bulges), so a solve never lands on the opposite side. On an
  elliptical arc the middle is halfway by parameter (angle of `Sketch::ellipse`), affine-natural.

## Editing operations

Trim, extend, offset, mirror, patterns, fillet, chamfer, split and break work on a copy and replace
the sketch only if every step succeeded. A changed curve is removed and inserted again under the
same ID (`restructure`), with every constraint still true of it. Joints are judged by a `TOLERANCE`
relative to the extent.

- Trim and extend (`trim.rs`): cutters are every other curve (construction and splines included, the
  target's own tangent handle lines not: they end on its fit points, along it, and shape it rather
  than cross it, `handle_lines`) and the two reference axes as infinite lines (`Cutter::Axis`; the
  origin and lone points are not cutters); targets are every curve but those, axes never trimmed or
  extended (`Reference`). A crossing at a curve's own end is a joint, not a cut.
  - Splines (`trim/spline.rs`) are cut where `Cutter::spline_cut_positions` finds crossings, by the
    parameter of the drawn `BSpline` (`Course::Spline`, period 1 when closed). A kept stretch is cut
    out exactly by blossoming (`Knotted::between`: the knots inside it, clamped at its ends, each
    control point the blossom of the polynomial piece under it at its knot window); a control point
    whose window and position are unchanged keeps its point and ID, every other is a new point and
    the old ones no curve uses go with their constraints. An open control spline or piece becomes a
    plain control spline when the stretch lies within one span or both its end spans are whole, else
    a `Piece` (a `Knotted` when its inner spans are uneven); a closed one is unrolled over two turns
    (`Knotted::periodic`, at its degree) and opens into one; a conic stays a conic (normalised
    middle weight gives the new rho; its `Rho` dimension is dropped). A fit-point spline's piece is
    cut out of its drawn curve the same way (`exact_fit_piece`: handles included, since the drawn
    curve reads them) and becomes a control spline, its first or last fit point kept as the end it
    still is and every fit point inside the stretch replaced by control points. A closed one is cut
    from the periodic spline its drawn curve clamps at the seam (`Sketch::closed_fit_periodic`, a
    `Periodic` of the handled or plain layout's knots and solved control points, the one
    `Sketch::spline` draws), unrolled over two turns (`Knotted::unrolled`, each knot past the
    window a turn after the one a period back), so a stretch over the seam is as exact as one
    within the turn. A fit point inside the stretch and clear of its cuts (a closed spline's fit
    points a turn on when before the stretch) that carries a constraint or is used by another curve
    or a tangent handle stays, as a point held on the piece by a `Coincident` (`fit_holds`, `Hold::On`), so its constraints and the curves ending
    on it keep working; it is no longer one of the curve's points, so it slides along the piece
    instead of shaping it. A handle whose anchor is such a point or a kept end becomes a `Tangent`
    between its line and the piece (`Hold::Tangent`; the `SplineHandle` goes, since a handle needs a
    fit spline): at a kept end it is the end's leg, inside the stretch the line touching the piece
    at its anchor (`sketch-solver.md`). `place_spline` and `add_spline_piece` add the holds after
    placing the piece and `drop_released` keeps their points. A refit could not keep the shape: a
    fit spline's knots and parameters follow from its points, so no choice of points on the piece
    reproduces its knots. Only where no exact piece exists (spans no spline kind holds) is the piece
    a fit spline of the same spacing through the cut and the fit points inside the stretch (a point
    within the tolerance of a cut gives way to it), its shape near the cut shifting slightly.
    `NoPiece` refuses a stretch with no such spline.
  - On a trimmed spline `Equal` and `Rho` are dropped; a `Coincident` point or `Distance` (where it
    measures on the spline) stays on the piece it lies on, moves to the far piece or is dropped with
    a removed stretch; `Tangent`, `Curvature` and `Angle` joined at a removed end are dropped,
    joined at the far end move to the far piece. The far piece of a split gets no constraint to the
    near one (no constraint holds two splines on one curve).
  - Extend carries a spline's end along its own continuation (`reach_along_spline`): the last
    polynomial piece run on past the end (a conic's own conic), searched for crossings in windows
    doubling from the end span's width (`MAX_DOUBLINGS`), stopping where the continuation turns a
    quarter turn from the end's direction, leaves `REACH_MARGIN` times the sketch's extent or
    passes infinity. A control spline or piece takes the longer end span (`Piece`, exact), a conic
    a new apex and rho, a fit spline keeps every point, its old end becoming a fit point. A closed
    spline is `Closed`.
  - A line cut by a collinear line, or a circle or arc by an arc on the same circle, is cut at the
    ends of the overlap: the cutter's ends inside the target (`overlap_ends`, same tolerance); the
    overlap's own crossings are not looked for. A whole circle on a circle, or a cutter whose ends
    lie outside the target, cuts nothing. Extend does not look for overlaps.
  - A spline lying along a line or a circle (`intersect::roots_along`) is met at the ends of the
    stretch where it coincides: a run of at least `MIN_OVERLAP_INTERVALS` sample intervals whose
    samples and midpoints lie within the tolerance, its ends bisected to where the spline leaves
    the tolerance, the crossings inside it (zeros of the side function all along) dropped. So a
    line or arc is cut where such a spline begins and ends on it, and a spline cut by a line or arc
    along it is cut at those ends and at the cutter's own ends lying on the stretch
    (`SplineMeeting::bounded_by`), as two collinear lines are. A tangent touch stays one crossing.
  - A spline lying along another spline (`intersect::spline_overlaps`: two offsets of one curve by
    the same distance, a trimmed copy on its original) is met only where the two part: the same
    runs of samples and midpoints within the tolerance of the other spline, measured by Newton
    from the nearest chord of the other's sampled polyline met in the crossing search
    (`chord_meetings`), its ends bisected and moved onto the other spline's end within the
    tolerance, and the polyline crossings inside it dropped before they are refined. A run
    reaching the spline's own end or seam is no cut, so a closed spline lying all along another
    is cut by neither (as a circle on a circle) and falls back to the axes. The runs are looked
    for along both splines, the same chord pass seeding the other's samples, since a stretch
    shorter than two sample steps of one can be long on the other (a short copy of a piece is all
    run on itself): a run along the other spline cuts this one at its parted ends and, the other
    being open, at its own ends, unless a run along this spline already holds that place, and
    the crossings it holds (by their parameter on the other) are dropped. Otherwise the
    near-parallel polylines cross once per sample interval, thousands of cuts each costing a
    closest-point search; with it two equal offsets of a closed spline cost about 360,000 `tally`
    units, mostly the closest-point searches of the samples
    (`a_closed_spline_lying_all_along_another_is_cut_by_the_axes_alone_in_bounded_work`).
  - A stretch shorter than two sample steps of both splines (a short span two cubics share with
    equal knots, or a short piece of one that is a span of the other) holds no such run, so it is
    found from the splines' polynomial pieces (`intersect::Pieces::shared_stretches`). Two piecewise
    polynomial curves coinciding along a stretch can part only at a knot of one of them, so each
    spline is split at its own knots and at the other's knots that lie on it (`piece_breaks`, each
    met by Newton from the chord pass's seed), and a run of consecutive pieces outside every
    sample run whose probes (`PROBES_PER_DEGREE` per degree plus one, ends included) all lie
    within the tolerance of the other is a stretch from its first break to its last: cut exactly
    where the two part, not where they leave the tolerance, and no cut at the spline's own end or
    seam. One no longer than the tolerance is a touch, left to the crossing search. Its brackets
    are the nearest samples beyond it outside the tolerance, swallowing crossings as a run's do,
    and since curves parting smoothly stay within the tolerance a little way past the break, where
    their polylines cross several times, a refined crossing landing there (`Overlap::reaches`,
    bisected to the tolerance's edge) is dropped. It costs a closest-point search per knot and a
    few per piece near the other spline, so a short copy lying on a spline costs work linear in
    the samples of both, as a crossing spline does
    (`two_splines_sharing_one_short_span_meet_at_its_ends`,
    `splines_with_other_knots_sharing_a_short_piece_meet_at_its_ends`,
    `splines_sharing_one_short_span_trim_and_break_each_other_at_its_ends`,
    `a_short_copy_lying_on_a_spline_costs_work_linear_in_the_samples_of_both`).
  - A run of samples parting from the other spline is cut at the same breaks when the two truly
    share the stretch it ends on (`Pieces::parted_at_breaks`): from the run's tolerance edge it
    goes inward to the first break where the gap is within `COINCIDENT_FRACTION` (1e-4) of the
    tolerance, and if every probe of the piece inside that break lies that close too, the run is
    cut there, its reach and brackets kept, as a short stretch's are. That bound is 1e-11 of the
    extent, far above the rounding between two copies of one piece (about 1e-15) and far below
    the tolerance, so cubics with equal knots and control points over several spans, parting
    slowly after a knot, are cut at that knot instead of about 0.2 mm on, while two curves that
    only stay within the tolerance of each other (an offset by less than it, a refit) are that
    close on no piece and keep the cut at the tolerance edge: moving theirs to a break could move
    it by a whole span
    (`splines_parting_slowly_from_a_long_shared_stretch_meet_at_its_knots`,
    `an_offset_pair_parting_slowly_is_still_met_where_it_leaves_the_tolerance`,
    `splines_parting_slowly_from_a_long_shared_stretch_trim_and_break_each_other_at_its_knots`).
    It costs one closest-point search per break walked over, plus the probes of one piece.
  - Dropped: `Equal` on a shortened line (kept only by the fillet and chamfer, below); `ArcLength`
    and `Sweep` on a shortened or extended arc (`keeps_sweep`; the sketch fillet does the same); any
    distance dimension between the two old ends or points joined to them by `Coincident`.
  - A `Midpoint` on a line, arc or elliptical arc a trim, extend, split, break, fillet or chamfer
    reshapes is relaxed, not dropped (`keeping.rs`): `restructure_leaving` hands the midpoints
    `keeps_length`/`keeps_sweep` refuse to `settle_midpoints`, which turns each, under its ID, flag
    and label, into `Coincident(point, curve)` when the point still lies within `SLACK` of the
    curve's drawn shape (`shape_of`, `Shape::closest`: the segment, arc or elliptical arc as it now
    is), else drops it. The middle of the shorter curve is not where the point is, so the point is
    never moved and never held at the new middle; a point on the part cut away has no curve left to
    stay on. A split and a trim of the middle offer the leftovers to the far piece
    (`settle_midpoints(&[piece], …)`), so the point stays on the line that now holds it. The relaxed
    constraint is a subset of the equations the midpoint held, so it adds no conflict and the
    sketch gains one degree of freedom per midpoint, which the user pins again if wanted. A
    constraint already holding the same point on the curve, or one `check_constraint` refuses (the
    point is an end of the curve), leaves nothing in its place.
  - An `Equal` between the two lines of a fillet or chamfer corner survives (`shorten_to`:
    `detach_equal_lines` before the reshaping, `restore_equal_lines` after) when both are lines and
    their new lengths agree within `SLACK`, which is how the corner's own geometry decides: a
    fillet takes the same tangent length from both lines of a corner, so equal lines stay equal and
    the constraint is equivalent to the one it replaces, adding no redundancy; a chamfer by one
    distance does the same, by two different distances the lengths differ and the `Equal` is
    dropped. An `Equal` with a line the operation does not reshape never survives, nor does one
    when only one of its lines is reshaped (trim, extend, split, fillet against an arc).
  - A split-off piece gets fresh IDs, the construction flag and `split_from`: the curve it came
    from (that curve's own original when it is a piece itself), so every piece of one curve names
    the same original (`Sketch::pieces_of`) and blends follow an edge onto them
    (`kernel-naming.md`). It is a map beside the entities, part of `same_geometry`, forgotten with
    the entity, kept by `restructure`, saved as the entity record's `split_from` key; split and
    break record it the same way (`add_piece`). A piece split from itself is `SplitFromItself`.
  - A line piece is `Collinear` with the kept part (or keeps horizontal or vertical and a new end
    on the kept line); an arc piece gets its own centre, `Concentric` and `Equal`. Tangent,
    parallel, perpendicular and angle constraints to a curve joined only at the far end move to the
    piece holding that end.
  - A new end joins its cutter: `Coincident` with the cutter's end point when the cut lies there,
    else a point on the cutter (a reference axis cuts a curve only when no other curve cuts it).
    End points no curve uses are removed.
  - `extend` moves an end to the nearest crossing beyond it and joins it the same way; an end
    shared with another curve, coincident with another point, fixed or held by any other active
    constraint (a dimension, `Symmetric`, a point's `HorizontalPoints`) is refused, the last as
    `Held` naming the constraint, so nothing vanishes unannounced. A point-on-curve `Coincident` on
    the end is replaced by the new joint, since trimming leaves every end on its cutter.
- Offset (`offset.rs`): `offset_chains` splits the chosen curves into chains and takes any number
  of them, ordering each run of lines and arcs joined end to end into one open or closed chain
  (walked from a free end so `Side` means the same on the working copy), a circle into a chain of
  its own, and an ellipse, elliptical arc or spline into a chain of its own (below); branches are
  refused, and so is an ellipse or spline with an end touching another chosen curve
  (`NotInChain`). `offset_chain` is the same for exactly one chain (`SeveralChains` otherwise).
  `offset_each` offsets every chain in one pass on a working copy that replaces the sketch only
  when all succeed, each chain to the side its closure names (`offset` gives them all one `Side`,
  `offset_both_sides` runs every chain both ways), so one undoable step and one refusal naming the
  first chain that fails. `Chain::outline` joins offset curves: smooth joints meet, line corners
  meet sharp, a convex corner with an arc gets a round arc about the original corner, a concave one
  is trimmed where the carriers cross. Two lines running on along one line (a side split in two)
  meet with only the `Coincident` (`Joint::Straight`, since `Tangent` refuses two lines): the
  second is `Parallel` to its original with its start on the normal through the original joint
  (`OnDirection`, `square`), so it neither slides nor repeats the first's distance.
  - A closing notch or tab is dropped (`Chain::settle`, repeated until nothing more drops): an arc
    whose offset shrinks to nothing (`Vanished`) and, each round, the stretch the joints trim back
    the furthest past nothing (`UsedUp`, its `run_along` the untrimmed offset at or below the
    tolerance). Neighbours across a dropped run re-meet without the original corner (`bridge`):
    sharp where their carriers cross; two lines running on in one direction along one line merge
    into one line (`Junction::Merge`, a `Stretch` made as the first's offset, so no joint is left
    free to slide); two lines running on in one direction side by side get a step (`Made::Step`,
    `Chain::step`), a line square to both at the distance beyond the corner where the outer one's
    original leaves the dropped run (its end, or the inner one's start when the outer comes after),
    so the step is the sharp corner's mitre a line corner gets; it is held `Perpendicular` to that
    original and at the `Distance` from that corner point, joined sharp, adding no freedom; two
    lines running back against each other whose offsets have passed or reached each other (a
    notch's walls) close too. A dropped curve gets no offset and no constraint, the outline adding
    no freedom. Refused, naming the first curve dropped (`Collapses` for an arc, `UsedUp`
    otherwise): a dropped curve at an open chain's end, fewer than two curves left, or neighbours
    that cannot re-meet (arcs whose carriers miss). A notch dropped stays closed when later edits
    widen it, as a vanished arc does.
  - `offset` holds the distance with the typed expression on the first curve and after every sharp
    corner; after a smooth joint or round corner it follows from the `Tangent` there, so a line only
    gets `Parallel` and an arc nothing. A closed chain's closing `Coincident` is added last, so the
    one relation a loop repeats is never a whole redundant constraint. A closed outline with a
    sharp corner is added starting after one (`Outline::held_start`, the returned curves still in
    the outline's order), since a first curve after a smooth joint would hold its distance on top
    of that joint's `Tangent` and pin the original by one degree of freedom.
  - The free ends of an open chain are held (`hold_free_ends`): the offset's first and last end
    point lies on the normal of the original end, a `Perpendicular through` (`OnDirection` with
    `square`) the original end for a line and a `Parallel through` the arc's centre along a
    construction radius to the original end for an arc, so the distance alone fixes the copy and
    the sketch gains no degree of freedom from the copy. A closed chain and the both-sides outline
    have no free end, a circle needs none.
  - `offset_both_sides` (`Chain::both_sides`, `Caps` of `Round` or `Flat`): a closed chain gets the
    two one-sided outlines; an open chain becomes one closed outline (`Chain::capped`): left
    outline, cap round the end point, right outline reversed, cap round the start point, the start
    cap's joint closing the loop. A round cap is a half circle centred on the end point
    (`Made::Cap`) joined by `Tangent` to both sides; a flat cap is a line through the end point
    (`Coincident`) `Perpendicular` to the end curve (square to a line, through an arc's centre),
    joined sharp. Either adds no freedom or redundancy. Caps crossing the outline are
    `CrossesItself`; an open elliptical arc or open spline (offsets are free splines) is
    `CapsOnSpline`. The outline is profile geometry even round a construction chain.
- Mirror (`mirror.rs`): points on the mirror line are shared, others copied with `Symmetric` to the
  original; arcs and elliptical arcs swap ends to stay counter-clockwise; circles and ellipses add
  `Equal` (`Sketch::copy_needs_equal`: an ellipse's minor radius is a variable its points do not
  hold, an elliptical arc's ends fix it unless both lie on its major axis); a curve that is its own
  image is left out (an ellipse centred on the line with axis along or square to it). No other
  constraint is copied, since symmetry holds the copy. A point already `Symmetric` about the same
  line, or joined by `Coincident` to one that is (`symmetric_partner`), takes that image, so a
  curve mirrored after its neighbour joins the image already there.
- Patterns (`pattern.rs`): `rectangular_pattern` repeats curves and lone points along any number of
  directions (`RectangularPattern::directions`, each a `PatternRow`: count including the original, a
  distance, a `Heading`, `reversed` and `Sides`; `RectangularPattern::distribution`), every
  combination of steps a copy (`RectangularPattern::copies`). The distance is the step
  (`Distribution::Spacing`) or the reach from the original to the last copy (`Extent`, the step
  `distance / (count - 1)` as an expression). A heading is an angle from the x axis or `Along` a
  line or axis (`square` for square to it), its direction read from the line as drawn
  (`Sketch::heading_direction`, the unit vector the app's pattern arrows stand along); the app and
  the MCP server default the second to square to the first. `Sides::Both` puts `count - 1` copies on
  each side of the original, each tied toward it. `circular_pattern` turns about an existing point,
  the origin included (`CircularPattern`: count including the original, over a full turn, a total
  angle, or `Spread::Symmetric`, `count - 1` copies each way up to the angle, the side turning
  clockwise tied by the negated step). `RectangularPattern::left_out` (each copy its steps along
  every direction, `has_copy`) and `CircularPattern::left_out` (turns from the original, negative
  the clockwise side of `Symmetric`, `turns`, `has_turn`) name copies not made, a `PatternCopy` read
  "copy 2" or "copy (2, 1)"; the original (`OriginalStays`), a copy the pattern does not have
  (`NoSuchCopy`) and every copy (`EveryCopyLeftOut`) are refused, and overlap and reach are checked
  over every copy, left out or not. Copies get fresh IDs and the construction flag; circles and
  ellipses an `Equal` to the original (`copy_needs_equal`), added after the ties so only the
  ellipse's already-held major radius is the dependent row and no tie is reported redundant.
  Instances capped at `MAX_PATTERN_INSTANCES`, within `MAX_LENGTH`.
  - Copies stay parametric, each tied to its predecessor (the first along each direction to the
    original), so editing the original or any spacing moves everything after it; a predecessor
    several steps away holds that many times the spacing (`Course::times`). Rectangular: every point
    tied to its predecessor by `HorizontalDistance` and `VerticalDistance` holding the typed spacing
    (a row along an axis with a literal angle uses the spacing itself and `HorizontalPoints` or
    `VerticalPoints` for the other component; any other angle, a parameter included, uses
    `abs(spacing * cos(angle))` and `abs(spacing * sin(angle))`; a heading along a line uses
    `Distance` holding the spacing and `OnDirection` through the predecessor along or square to the
    line, so the copies turn with it, the line among the copied items included). A copy's
    predecessor (`Tree`, copies taken fewest steps from the original first, round again until none
    is left) is the nearest kept one nearer the original along its first direction with a step, else
    along another direction, else the nearest already tied one along any one direction beyond it
    (`tie_along_one`); with nothing left out that is the copy a step nearer along the first
    direction, and the ties form a tree rooted at the original. A copy with no tied copy in line
    with it (its row and column toward the original left out, none beyond tied) is tied to the
    nearest tied copy by the combined steps (`Step::Across`, `across_constraints`:
    `HorizontalDistance` and `VerticalDistance` holding `abs` of the sum over the directions of
    steps, flip, spacing and the cosine or sine of the angle, a literal axis direction adding
    nothing to the component it lacks, `VerticalPoints` or `HorizontalPoints` when nothing does).
    Only angle headings sum that way, so a direction along a line in such a step is refused
    (`CopyCutOff`, naming the copy): a helper point between the steps would hold it, but a free
    point is a layout point a hole drills, and a construction line to a copied point takes that
    point out of the layout. A kept turn's predecessor is the nearest kept turn toward the original
    on its side, its `Angle` the step times the turns between (`turned_by`). Circular: every point
    tied by two construction lines from the centre (`Equal` and an `Angle` holding the step: total
    over count minus one, or 360° over the count), created once per point and instance; the origin
    as centre gets a point `Coincident` with it to start the lines from, since a line cannot end on
    a reference.
  - A point a curve already holds on its own circle or ellipse (an arc's end; an elliptical arc's
    end not setting the minor radius, the one farther from the major axis, both when both lie on
    it) is tied by one row, not two, or none when two curves hold it (`implied_gradients`,
    `kept_rows`): the row whose direction is least along the curve's gradient there, so no tie is
    reported redundant.
  - No constraint among the copied items is copied (a copy tied point by point is already as
    constrained as its original; repeating them would make a whole copy redundant, as with mirror).
    A `Fix` on an original does not reach the copies, so fixing the original moves them.
  - Selection points on the centre are shared by the copies and held by a `Coincident` when not
    already; a circle centred on it is its own image and left out. `PatternError` refuses nothing
    selected, no direction (`NoDirections`), count below 2, over the cap (both sides counted), zero
    spacing or extent, a heading that is no line (`NotALine`) or a line of no length
    (`NoDirection`), any two directions parallel, copies landing on each other or on the original
    (`OverlappingCopies`: three or more directions reaching one place by two routes, such as
    three sides of a hexagon at one spacing), a
    centre that is not a point, nothing off the centre, a total angle of 0° or a full turn or more,
    a symmetric angle of 0° or a half turn or more each way, geometry past `MAX_LENGTH`.
    `rectangular_image` and `circular_image` give every copy faceted for a preview without
    touching the sketch (`CopyImage`: its `PatternCopy`, whether it is left out, curves and
    points).
- Ellipses as cutters (`intersect::Shape::Ellipse`, crossings by sampled roots along the ellipse as
  for splines; two ellipses by the roots of one's level along the other,
  `intersect::ellipse_ellipse`) in trim, extend and break. Trim takes a `Course::Ellipse` cut by
  the crossings of the whole ellipse with each cutter (`Cutter::ellipse_cut_positions`; one lying on
  the same ellipse cuts at its ends): a whole ellipse cut twice opens into an elliptical arc keeping
  its constraints; an elliptical arc is shortened (`keeps_sweep`) or split into two arcs sharing
  centre and axis point, the far piece held to the kept one by `Equal` (then holding only the minor
  radius). Split and break take elliptical arcs: pieces share centre and axis point, and the shared
  point fixes one minor radius for both except on the major axis (`lies_on_major_axis`), where an
  `Equal` holds them. Extend carries an elliptical arc's end round its ellipse to the nearest
  crossing beyond it (`reach_around_ellipse`, `Reach::AroundEllipse`); a whole ellipse is `Closed`
  and cannot be split or broken.
- An ellipse, elliptical arc or spline offsets as a fit-point spline (`offset/around.rs`, `Free`;
  `Chain::follows` is false), its fit points the exact offset at even parameter steps (the curve's
  parameter for an ellipse, the spline's parameter span for a spline), doubled from
  `FIRST_FIT_POINTS` (a share for an arc; four per control point for a spline, at most
  `MAX_FIT_POINTS`) until the centripetal spline strays from the offset by at most `FIT_TOLERANCE`
  of the curve's reach (at most `MAX_FIT_POINTS`); closed for a whole ellipse or a closed spline,
  open end to end otherwise. A fit is checked at `CHECKS_PER_SPAN` points of each span between fit
  points, each measured from the curve point a few Newton steps find from the span's own share of
  the curve (`Free::distance_near`, wrapping round a closed curve), stopping at the first that
  strays; the self-crossing check sweeps the sampled segments in order of their least x. So an
  offset's work grows with its fit points, not the curve's control points, and never with their
  product (`offset/tests.rs` pins the fuzz-found cases in `solve/tally.rs` units against
  `FRAME_OF_WORK`, about 100,000 units or a 60 Hz frame at the 0.15 to 0.2 µs a unit measured).
  Inward past the tightest bend (sampled signed curvature times the distance reaching one,
  `collapses_under`) is `Collapses`; a spline whose fitted offset crosses itself (sampled segments
  properly crossing, `crosses_itself`) is `CrossesItself`, and one whose control points all lie
  within `TOLERANCE` of the first (`has_length`) is `NoLength`, since its offset never fits and
  would otherwise be `MAX_FIT_POINTS` coincident points. The spline has no constraint to the
  original (none could hold along its length), so it adds its fit points' degrees of freedom and the
  app says it will not follow; an open spline's free ends are not held. A spline of any kind (fit or
  control point) is read as its curve. Such a curve chosen with a chain it touches is `NotInChain`;
  beside chains it does not touch it is offset with them. `Sketch::curve_crossings` gives where a
  spline or ellipse crosses another curve.
- Fillet (`fillet.rs`): a `Corner` is where exactly two lines, arcs, elliptical arcs or open splines
  end, kept by one of its points. `rounding` refuses a radius whose touching point would not lie on
  a curve short of its far end (`TooLarge`). Between lines and arcs the centre is where their offset
  carriers cross; with an elliptical arc the centre rolls along the ellipse at the radius on the
  inside (`rolled_center`: first root from the corner along the arc of the other side's signed
  distance minus the radius, over `ELLIPSE_SAMPLES`, bisected; the other side's distance being the
  line's, the circle's or the closest point's on its whole ellipse). `fillet` adds the arc `Tangent`
  to both with a `Radius` dimension and keeps the corner point as a sharp held on both carriers by
  `Coincident`, so dimensions, fixes and symmetry on the corner still hold.
  - A spline (`Leg::Spline`, any kind but closed) rolls the centre like an ellipse, its parameter
    from the corner end (`fillet/spline.rs`): the centre is the point offset from the curve by the
    radius on the corner's side, the first root along it of the other side's signed distance minus
    the radius. The touching point is the closest point of the open curve to the centre; it must
    lie short of the far end and at the radius from the centre (`holds_radius`, else `TooLarge`: a
    bend tighter than the radius). The spline is cut there exactly (`cut_spline_end`: the
    blossoming and fates of a trim, the corner's end point kept for `merge_point`, the touching
    point the new end), so it becomes a control spline, and the arc is `Tangent` to it at the
    shared end. No constraint holds a point on a spline's continuation, so the sharp is held only
    on the non-spline curves (`carried_curves`); a fillet whose sharp nothing else uses removes it,
    keeping the sketch's freedom unchanged, and a chamfer keeps it for its `Distance` dimensions.
    A chamfer at a spline's end cuts by chord distance like an ellipse's; its angle form holds
    an `Angle` between the cut and the spline's tangent leaving the new end (the cut spline keeps
    the original's tangent there), as for an arc.
- Joining non-meeting curves first (`fillet/crossing.rs`): `join_at_crossing` takes a `Pick` on each
  (curve and a point on it), the corner at the crossing of their carriers nearest the picks
  (`NeverMeet`, `SameCurve`), and replaces the end on the far side of the corner from the pick with
  one shared point there, as trim does (`keeps_length`/`keeps_sweep`, distance dimensions between
  old ends dropped, unused old ends removed; midpoints relaxed likewise). An end that must move
  outward is checked as extend checks it (`Held`); an arc or elliptical arc whose crossing lies off
  it extends its nearer free end round its circle or ellipse (by angle or ellipse parameter, as
  extend's `reach_around_ellipse` does), keeping its minor radius. An elliptical arc's carrier is
  its whole ellipse (`fillet::whole`): crossings by `intersect::crossings` against a line or circle
  carrier and `intersect::ellipse_ellipse` between two, none for two arcs of one ellipse
  (`same_ellipse`). A circle becomes the arc from the corner to the next crossing round it on the
  picked side (up to four against an ellipse; a pick past both neighbours takes the angularly nearer
  side), that end held on the other curve by `Coincident`, so a later join on the same circle
  extends it round. Curves already meeting are left alone. A spline joins too
  (`fillet/crossing/spliced.rs`, any other curve but a whole circle, `CircleToSpline`; a closed
  spline is refused as not a curve it can fillet): its carrier is the drawn curve with its two
  continuations (`SplineCarrier`, `trim/spline/carrier.rs`: the end polynomial pieces run on past
  each end by the lengths `reach_along_spline` would search, until the continuation turns back or
  leaves the bound), the crossing is found with that carrier against the other's whole carrier (a
  spline's own continuation against it for two splines) and the corner is the one nearest the picks.
  A corner inside the spline cuts it there keeping the picked side (`cut_spline_end`, as a fillet
  does), one past an end carries that end along its continuation to it (`extend_spline_to`:
  `SplineSource::extended` with the shared point as the new end, the old end removed with its
  constraints as extend does, `Held` when it is joined or fixed), and one at an end leaves it. The
  shared point is held on the other curve (a line, arc or elliptical arc stretched to it as above)
  and lies on the spline's drawn or extended curve, which no constraint holds beyond the old end, so
  the spline's freedom is its control points' as ever. `crossing_picks` gives picks for two selected
  curves: the crossing nearest both drawn curves, a line's, arc's or elliptical arc's longer part, a
  circle's side making the blunter corner (two circles: each its side away from the other's centre).
- Chamfer (`fillet.rs`, same corners): a `ChamferSize` is one distance for both curves (`Equal`), a
  distance on each (`Distances`) or a distance on the first and the cut's angle
  (`DistanceAndAngle`), each a `Dimensioned` (typed expression and value). `bevel` finds the points
  at the distances from the corner on each curve (along a line, by chord on an arc or elliptical
  arc), refusing one past a curve's far end (`TooFar`) or a distance not above zero. With an angle
  the first point is at the distance and the second where a ray from it, turned by the angle from
  the direction back to the corner toward the second curve, meets that curve (`AngleMisses`,
  `AngleOutOfRange` outside 0° to 180°). `chamfer` shortens both curves (`shorten_to`, shared with
  the fillet), joins them with a line and keeps the sharp the same way. It holds a `Distance` from
  the sharp to each new end with that side's typed expression, so either side can change alone;
  with an angle, the first end's `Distance` and an `Angle` between the cut and the first curve
  measured inside the cut-off triangle (`from`, `to`, `reversed` giving a positive drawn value are
  found by measuring, `AngleNotHeld` if none does; an elliptical arc's measured from its tangent at
  the new end).
- Insert a control point (`insertion.rs`): `insert_control_point(spline, near)` adds one control
  point to a control spline, open or closed, a piece or a knotted spline, keeping the curve exactly:
  a knot goes into the span at the parameter closest to `near` (clamped `SPAN_MARGIN` of the span
  from its knots so no span collapses), else into the span with the longest curve that leaves its
  neighbours alone.
  - Open cubic (four points or more): Boehm's knot insertion (`Knotted::inserted`, in homogeneous
    coordinates like the blossoms). The knot replaces the two control points before the span's end
    by three, so those two keep their IDs and move along the polygon, the third is new and gets the
    next place in the list, and the result is `Part::kind` (a `Piece` or `Knotted`).
  - Closed (`Plan::looped`): the same insertion round the loop on the periodic knots
    (`curve::looped_knots`, at the spline's degree), giving a closed `Knotted` (cubic) or closed
    `Graded` of one more span. The lists are rotated so
    the first span still starts at parameter zero, so the curve keeps its parameter as well as its
    shape; a point inserted in the last two spans moves the first points, and the new point may
    head the list.
  - Two points (degree one): the new point goes on the line at the parameter, giving a quadratic on
    the same segment (`Plan::straight`); nothing moves.
  - Three points (degree two): degree elevation to the cubic Bézier of four (`Plan::elevated`),
    exact in curve and parameter; the middle point moves to one inner place and the new point takes
    the other, the new one on the side of `near` (the far side without it).
  Moved points may not break a constraint, so they must be free: no constraint, no other user, not
  projected, listed once (`InsertError::HeldPoint` names the first that is not; with no `near` the
  next longest span is tried). Constraints on the spline itself hold, since its curve does not
  change. Refused with `FitSpline`, `Conic` (its halves would be rational arcs needing weights no
  kind but the conic holds), `Projected`, `NotASpline`. It works on a clone, so a refusal changes
  nothing.
- Degree (`degree.rs`): `set_spline_degree(spline, degree)` gives a control spline, open or closed
  (plain, piece, knotted or graded), a degree up to one less than its points (a closed one at
  most `most_looped_degree`, never below three for a closed spline of three or four points),
  keeping the points and resetting the knots to even spans, so the curve changes shape and the
  solver holds every constraint on it as before (`Curvature` goes when the degree becomes one; a
  closed spline of degree one is a polygon). `DegreeError` refuses a fit spline (it has no degree
  to choose), a conic, a projected one, a degree out of range or past what the points carry, and a
  degree it already has. `spline_degree` gives a spline's degree (`SplineKind::degree_of`).
- Split (`split.rs`): `split_at` cuts a line or arc at an existing point on it between its ends
  (`check_split`), which becomes the end both pieces share, its `Coincident` on the curve dropped. A
  line's pieces are `Collinear` or each keeps horizontal or vertical; a point that was the line's
  `Midpoint` makes the pieces `Equal`. An arc's pieces share the centre, so one radius with no
  constraint added. Tangent, parallel, perpendicular and angle constraints joined at the far end
  move to the far piece (`far_constraints`, as trim). A spline (`split_spline` in `trim/spline.rs`)
  is cut at the parameter of the drawn `BSpline` closest to the point, both pieces exact by the
  blossoming trim uses (`spline_halves`): the point is the last control point of the near piece and
  the first of the far one, the constraints fall as in a trim of the stretch (`spline_fates`), and
  the pieces get no constraint to each other. Control splines, pieces, conics and fit-point splines
  split (a fit spline's pieces are control splines, its held fit points held on the piece they lie
  on and its handles there tangents, as in a trim); a closed one (`ClosedSpline`: one point only
  opens it) is refused in words, as are circles, whole ellipses and projected curves.
- Break (`breaking.rs`): `break_curve` splits a line, arc, elliptical arc or open spline at
  every crossing with the other curves and the two axes, found as trim finds cuts (`open_cuts`).
  Each cut goes through `split_at` from the curve's start toward its end, the next cut lying on the
  piece just made, so `Collinear` constraints chain without repeating. The cut point is the end
  point of a cutter lying there when one does, else a new point held on the cutter by `Coincident`
  (an axis included); a crossing shared by several cutters is joined to one. Pieces keep the
  curve's constraints as a split does and are fully determined by the crossings, so the degrees of
  freedom of lines and arcs do not change (a spline's pieces add control points).
  `break_curves` breaks each of several curves in turn on a working copy, skipping those that
  cannot break (circles, whole ellipses, closed splines, reference or projected
  curves, curves crossing nothing); `BreakError` names the curve for a single refusal, else
  `NothingToBreak` or `NothingSelected`.

## Relations the geometry shows (`inference.rs`)

- `Sketch::shown_relations` finds relations a drawing already shows within a `Tolerance` (distance
  and angle; `Tolerance::of` is `RELATIVE_DISTANCE` of `Sketch::extent` and `ANGLE_DEGREES`), for
  the `RelationKind`s asked, in this order: coincident ends (curve ends, lone points, the origin,
  never two ends of one curve), concentric circles and arcs, points mirrored about an axis (the
  reference axes and construction lines; arc centres left out), horizontal and vertical lines,
  tangents (a line or arc leaving a joint along another, a line or circle grazing a circle within
  both drawn curves), perpendicular directions (one per pair of slanted direction groups, a joined
  pair preferred), parallels and equal lengths and radii (each group chained to its first). Points
  match through a grid of tolerance-sized cells and direction/size groups anchor at their smallest,
  so a large import costs no pairwise scan. A candidate the sketch refuses (`check_constraint`),
  restates or contradicts (`Relations`, which also records earlier candidates) is left out.
- `Sketch::inferred_relations` keeps those that hold (`keep_holding`): solve first
  (`InferenceError::Unsolved`), then add each kind as a stage on the solved geometry of the one
  before, so a relation earlier ones imply is named redundant by the rank analysis and dropped. A
  conflicting stage drops the newest candidate of each conflict and solves again; one whose solve
  moves any point or radius more than `MOVE_LIMIT` tolerances is tried one candidate at a time,
  each kept only when it solves, adds rank and stays within the limit. Returns what is kept with
  the degrees of freedom left.
- `Sketch::datum_dimensions` (`datum.rs`) dimensions what is still free from a datum point (origin
  or any point; else `InferenceError::NotAPoint`) at measured values through `keep_holding` in one
  stage, so only rank-adding dimensions are kept: the datum's horizontal and vertical distances
  from the origin (unless it is the origin or fixed), each circle's diameter, arc's radius and
  ellipse's minor radius, then every other free point's horizontal and vertical distance from the
  datum, nearest first so a rectangle cornered on it gets width and height. An offset within the
  tolerance gets `VerticalPoints` or `HorizontalPoints` instead. Fixed and reference geometry is
  left out.

## Checking a sketch (`check.rs`)

- `Sketch::flaws` names what the eye misses within a `Tolerance`: curves of no length
  (`Flaw::NoLength`: line, arc length or radius, or every spline control point within the
  distance), ends of different curves within the distance and not joined (`NearlyJoined`, with the
  gap; a no-length curve's two ends count as joined), and a line, circle or arc lying on another
  (`OVERLAP_SAMPLES` points along it all within the distance: `LiesOn`, the newer on the older when
  each lies on the other) or sharing a stretch (two or more samples: `Overlaps`). Projected and
  reference geometry left out; pairs found by a sweep over boxes.
- `Sketch::fix` gives each flaw's repair as entities to remove and constraints to add (`Fix`): a
  `Coincident` for nearly joined ends; a no-length curve removed (its points no other curve or
  constraint uses go with it, the two kept ends joined); a curve lying on another removed the same
  way, each kept end not already joined to an end of the other held on it by `Coincident`. A
  partial overlap has no fix (`Fix::is_empty`): which piece to keep is the user's choice.

## Tangent circles (`tangent_circle.rs`)

- `tangent_circle` draws a circle tangent to three of the sketch's lines, circles and arcs (an arc
  counts as its full circle, an axis as the infinite line), or to two at a given radius, held by a
  `Tangent` to each and, for two, a `Radius` holding the typed expression (`Dimensioned`).
  `TangentError` refuses any other count, a radius with three curves, none with two, a curve chosen
  twice, a point or spline, a radius not above zero, no touching circle, and one past `MAX_LENGTH`.
  Curves whose offsets coincide (parallel lines at twice the radius, three parallel lines) have no
  discrete solution and are refused as no circle.
- `tangent_circle_near` finds every circle (`TangentCircle`) over each side choice (outside or
  inside a circle, either side of a line), keeps those touching every curve within a tolerance
  relative to their reach, and takes the one whose centre is nearest the given point, the smallest
  when none. Two curves offset both by the radius and intersect the offsets (`fillet::centers`).

## Blend curves (`blend.rs`)

- `blend` joins two curve ends (`BlendEnd`: a line, arc or spline and one of its end points,
  `Sketch::ends_of_curve`) with a new spline held by `Coincident` from each end to the picked
  point, `Tangent` to each curve and, for `Continuity::Curvature`, `Curvature` to each. It is
  ordinary geometry; projected curves can be blended.
- `blend_curve` gives control points for the preview without touching the sketch, and `blend`
  starts the spline from exactly them, so the first solve moves nothing. Tangent: a cubic of four
  points. Curvature: six, the third offset square to the direction so the spline bends as the curve
  does (arc `1/r`, line zero, spline its own end curvature; `unit_bend`).
- `BlendError` refuses: a curve with no ends, a point not an end of its curve, both ends on one
  curve, ends already at one place, an end with no direction, control points past `MAX_LENGTH`, and
  curves already joined so the solver would read the spline's other end as the joint (`joined_ends`,
  the joint search `Tangent` and `Curvature` use). A curvature blend to a two-point spline is
  refused by `Curvature` itself (`Edit`).

## Spur gears, pairs and sprockets (`gear.rs`, `gear/pair.rs`, `gear/sprocket.rs`)

- `SpurGear`: module, tooth count (`MIN_TEETH..=MAX_TEETH`), pressure angle in degrees
  (`MIN_PRESSURE_ANGLE..=MAX_PRESSURE_ANGLE`), profile shift in modules, root fillet radius, bore
  diameter (0 for none) and backlash (0 for none). `GearCircles` are the standard ones (pitch `m z / 2`, base pitch times
  `cos α`, tip `ADDENDUM` and root `DEDENDUM` modules either side, moved out by the shift).
- `SpurGear::outline` refuses in words (`GearError`): a tooth count undercut at the shift (rack rule
  `1 - x - z sin²α / 2` with `UNDERCUT_SLACK` modules of grace, so 17 teeth pass at 20° with no
  shift; names the fewest teeth and least shift), teeth coming to a point (`MIN_TIP_LAND`), a root
  circle through the centre, teeth meeting at the root, a root fillet too large (names the largest,
  `largest_root_fillet`), a bore leaving under `MIN_RIM` modules, a negative backlash
  (`BacklashNegative`) or one thinning the tip land below `MIN_TIP_LAND` (`BacklashTooLarge`, naming
  `largest_backlash` rounded down to a micrometre), anything past `MAX_LENGTH`.
- Backlash is the pair's circumferential play on the pitch circle, as Onshape's spur gear script
  takes it: each gear's tooth is thinned by half of it, both flanks moved in by a
  quarter along the pitch circle (`SpurGear::thinning`, the half-tooth angle at the pitch circle less
  `j / (2 m z)`), so two gears drawn with the same value, as a pair always is, mesh with exactly
  that play and the centre distance stays standard. The circles do not change. `unthinned` holds
  every check but the backlash's, so `largest_backlash` is worked out from the tooth before
  thinning, and `checked` thins it and then tests the gap.
- One tooth's upper half is worked out in its own frame, then mirrored and turned to every tooth.
  The flank is a clamped control spline of 4 to 6 points fitted to the involute with the roll angle
  as parameter (arc length has no closed form and the involute leaves the base circle at a cusp)
  within `FLANK_TOLERANCE` modules (`fit::least_squares`, end points pinned). The involute starts
  `START_ROLL` above the base circle; a radial line runs to the root circle when the root lies
  below it. The outline (`GearPiece`s in order, each starting where the last ended): tip arc, flank,
  line, fillet, root arc, then the next tooth.
- A single gear is normally a stored `Gear` (above), not curves: the Spur gear panel and the MCP
  `gear` operation add one (`Sketch::add_stored_gear`), and older sketches keep the free geometry
  they were drawn as. `Sketch::add_gear`, `Sketch::add_gear_pair` and `Sketch::add_sprocket` draw
  the free forms, which only tests use now; the rest of this section describes the shape both
  produce. A pair is two stored gears the same way (`Sketch::add_stored_pair`, below) and a
  sprocket is a stored `Gear` with a chain (`Gear::sprocket`, below).
- `Sketch::add_gear` draws it about a `GearCentre`: a free position gets a new point, an existing
  point is shared, the origin gets a point held on it by `Coincident`. Pieces share end points, tip
  and root arcs share the centre, and the pitch, base, root and tip circles are construction circles
  on it, so the outline is one closed profile and the bore a circle inside it. No other constraint:
  a gear drawn this way does not follow later changes to its values. The drawing is shared
  (`Sketch::draw_toothed`: circles, then the closed outline, then the bore), as is the placing of
  the centre (`wheel_centre_position`, `wheel_centre_point`).
- `SpurGear::outline_turned` turns the whole outline about its centre; the tooth centred on the +x
  axis is the unturned one.
- `GearPair` (`pair.rs`): a driver, the partner's tooth count and bore, and the direction of the
  line of centres in radians from +x. The partner shares module, pressure angle, root fillet and
  backlash and takes the opposite profile shift (`GearPair::partner`), so the standard centre distance
  `m (z1 + z2) / 2` (`centre_distance`) holds with a tip clearance of `DEDENDUM - ADDENDUM`
  modules and the driver's backlash split evenly either side of each tooth. It sits that far from
  the driver along the direction
  (`partner_centre`), turned by `PI + PI / z2 + direction (1 + z1 / z2)` so a gap of its own lies
  on the line of centres where the driver's tooth points (`partner_turn`, which also takes the
  driver's turn, the partner counter-turning by the tooth ratio). A partner that cannot be cut is
  refused as `GearError::Partner` naming the meshing gear. `GearPair::outlines_turned` works both
  outlines out.
- `Sketch::add_stored_pair` is what the Spur gear panel and the MCP `gear` operation add: the
  driver as a stored `Gear` and the partner as a meshing one (`Gear::meshed`) whose driver is the
  new gear, on a new centre point put where the pair's numbers place it (the solve then keeps it
  there, `Sketch::evaluate`). The numbers of a `GearPair` only place the partner and test that
  both can be cut before anything is added; the stored expressions are what follow later changes.
  `Sketch::add_gear_pair` works both outlines out before drawing either, puts the partner on a new
  centre point joined to the driver's by no constraint, and gives it its own construction circles
  and bore.
- `Sprocket` (`sprocket.rs`): a `ChainSize` (designation, pitch, roller diameter; `ChainSize::ALL`
  holds the ISO 606 A and B series from 05B to 48B, `DEFAULT` is 08B), a tooth count
  (`MIN_SPROCKET_TEETH..=MAX_SPROCKET_TEETH`) and a bore. The pitch circle is `p / sin(180° / z)`
  across, through the roller centres. Each gap is made of the ISO 606 annex values, in the middle
  of their limits: a seat arc about the roller centre of radius `0.505 d1` (the least ISO allows)
  over `130° - 90° / z`, a flank arc tangent to it, curving the same way, of radius the mean of
  `0.12 d1 (z + 2)` and `0.008 d1 (z² + 180)`, running to the tip circle of diameter
  `d + p (1.125 - 0.8 / z) - d1` (between the ISO least `d + p (1 - 1.6 / z) - d1` and greatest
  `d + 1.25 p - d1`), and a tip arc on that circle to the next gap. Lines are not part of this
  form. Teeth coming to a point (`MIN_TIP_LAND` of the pitch) are refused as
  `GearError::SprocketPointed`; the bore leaves `MIN_RIM_PITCHES` pitches below the root.
  `SprocketOutline` pieces are `GearPiece`s in the same order as a gear's (gap: lower flank, seat,
  upper flank, tip arc); the pitch, tip and root circles are construction circles
  (`Sketch::add_sprocket` draws them as free curves). The first gap lies on the +x axis, and
  `Sprocket::outline_turned` turns the whole outline about the centre. `Sprocket::check` runs every
  refusal of `outline` but the reach, so a stored sprocket is checked without building it.
- A drawn sprocket is a stored `Gear` (`Gear::sprocket`: chain, teeth, bore and turn), regenerated
  at every solve from its expressions like a spur gear, and its pieces are named by gap and segment
  (above).

## Faceting and splines (`curve.rs`, `fit.rs`)

- Curves are drawn as polylines within a chord tolerance (`Faceting`, bounded counts per turn and
  `MAX_SEGMENTS`); `Faceting::within` accepts any value (NaN or below zero as the finest). Trim
  pieces and extensions are faceted the same way.
- Sketch splines are clamped, degree `min(MAX_SPLINE_DEGREE, points - 1)`, exact derivatives,
  banded elimination (`banded.rs`); control splines have uniform knots. `BSpline::fit` approximates
  a dense polyline within a tolerance, `interpolate` passes through points at evenly spaced
  parameters, `through` follows unevenly spaced points without loops.
- Centripetal fit splines (`spacing.rs`, `FitLayout`) use parameters stepping by the square root of
  the distance (`centripetal_parameters`, each step at least `SHORTEST_GAP_SHARE` of the mean, so
  repeated points stay solvable): chord length bulges the long gap beside a tight cluster and even
  steps loop and backtrack. A closed one whose points read the same both ways round from some
  place (X, Y, X, Z from Y; X, Y, Y from X) has a layout mirrored there and at the opposite place
  (Z; between the two Ys), so the curve retraces itself and turns back at a cusp at each. Open:
  `interpolate_centripetal` (`averaged_knots`, banded collocation).
  Closed: `interpolate_closed_centripetal`, a periodic cubic with knots at the parameters round the
  loop (`looped`) solved as a cyclic system (`periodic_through_knots`), clamped at the seam by
  `BSpline::periodic_on`.
- `BSpline::periodic` is the uniform cubic over the points round a loop (`periodic_knots`), clamped
  at its seam by knot insertion so ends meet with equal first and second derivatives;
  `interpolate_closed` passes through the points at knots `i / n` (`periodic_through`).
  `BSpline::conic` is a rational quadratic; `weights` is the one rational case, and the rational
  basis and derivatives (`rational_basis`) serve curve and solver alike.
- A spline meets a line or circle where its signed distance changes sign between samples
  (`intersect::spline_roots`, bisected); a dip toward zero without a sign change is searched by
  golden section (two crossings, or one touching point within the tolerance); an end of the
  sampled range within the tolerance of the other curve is a crossing, so a point the solver held
  at a spline's end on a circle is found there again. Two splines cross
  where their sampled polylines do, refined by Newton on both parameters
  (`intersect::spline_spline`) and kept when both curves meet within the tolerance; where one
  lies along the other they meet at the ends of that stretch instead (trim, above).
- The chord pass behind it (`chord_meetings`: the polylines' crossings and each sample's nearest
  chord on the other) tests only chords whose boxes, grown by the tolerance, overlap. Each
  polyline's chords are grouped in runs of `CHORDS_PER_BLOCK` (32) under one bounding box
  (`chord_blocks`, NaN coordinates left out of it); a block of the first is tested against every
  block of the second, and each of its chords only against the blocks near it and their chords, in
  the order testing every pair would take, so its crossings and seeds are bit for bit those of the
  pair-by-pair pass
  (`the_chord_pass_meets_exactly_the_chords_that_testing_every_pair_does`). Testing every pair costs
  the product of the samples: breaking one of four offsets of 513 fit points (8,208 samples each)
  took 205 million `tally` units against the other three, and the fuzz target timed out on a break
  and two trims of them; blocked it takes 1.2 million, mostly the closest-point searches of the
  samples lying near the other spline
  (`a_long_spline_on_its_copy_meets_its_chords_in_work_linear_in_its_samples`,
  `offsets_of_offsets_of_a_folded_fit_spline_are_broken_and_trimmed_in_bounded_work`).
- `closest_spline_parameter` evaluates each sample once and each chord's foot once, comparing the
  feet by their stored distances, and finds bit for bit what evaluating both ends of every chord
  and each foot per comparison did
  (`the_closest_parameter_evaluates_each_sample_once_and_finds_what_it_did`): two curve
  evaluations per sample rather than four, in a search trim, split and break run for every cut.
