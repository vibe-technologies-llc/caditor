---
paths:
  - "crates/caditor-kernel/src/build/**"
  - "crates/caditor-kernel/src/boolean/**"
  - "crates/caditor-kernel/src/blend/**"
  - "crates/caditor-kernel/src/shell/**"
  - "crates/caditor-kernel/src/pattern/**"
  - "crates/caditor-kernel/src/enclose/**"
  - "crates/caditor-kernel/src/box_tree.rs"
  - "crates/caditor-kernel/src/thread/**"
  - "crates/caditor-kernel/src/coil/**"
---

# Builders (`build/`)

- `extrude(plane, regions, LinearExtent, feature)` and `revolve(plane, regions, Axis2,
  AngularExtent, feature)` plan vertices, edges and faces, merge coincident vertices within a shell,
  name every face and edge and emit through `SolidBuilder`: valid or a `SweepError`.
  `build::plan::Plan` also builds boolean results, blend corners and the shell's inner solid, with
  explicit pcurves.
- `Plan::label` labels the faces added after it. When building fails, `ValidationError::faces` maps
  the error to its faces and the failure returns as `PlanError::Labelled` with their labels: the
  region's sketch entities for `extrude` and `revolve` (`SweepError::Invalid { entities }`), the
  source face index for the shell's inner solid. A tessellation error naming a face or edge (a
  boundary crossing itself, a point the triangulation cannot hold) maps to that face or the faces
  of that edge. `Plan::build_placed` also returns the plan face each built face came from.
  `Plan::retire` leaves a planned edge out of the build once no face uses it (the shell's slits).
- Revolve: a circle reaches the axis when its gap is within the revolve's tolerance, so a circle
  tangent to a slanted axis makes a horn torus with a pole, never a `Torus` with radii differing by
  rounding. An arc whose circle passes the axis but which stays clear of it by more than the
  tolerance (`nearest_to_axis`) is an exact spindle `Torus` (so a shell or offset face can move a
  rim fillet); one ending on the axis, or a circle centred behind it, is the `Revolution` of its
  rational arc. A line whose ends differ in height by at most `FLAT` is a plane, any steeper one a
  `Cone`, which therefore accepts slopes down to `MIN_FLAT_ANGLE` off square so no line falls between
  the two. A profile right of the axis is revolved about the reversed axis. Lines on the axis
  become shared cap edges or nothing, endpoints on it poles; a full turn has no caps (holes become
  void shells). Extrusion and revolution faces get exact straight pcurves; the rest are fitted.
- The start cap is the one at the extent's start (the sketch plane for `one_side`) whichever way
  the sweep runs, so flipping the direction keeps every name.
- A `LinearBound` is an offset along the sketch normal or a `Plane` met by the profile moved along
  the normal (`LinearExtent::between`). A plane level over the profile is an offset; otherwise the
  cap is tilted (a line's edge the line between its moved ends, a circle's or ellipse's the ellipse
  from the moved conjugate diameters, a spline's the spline of its moved control points; cap
  pcurves shift by the edge's parameter offset). An ellipse's side is an `Extrusion` of its
  `Curve::Ellipse`; a revolved ellipse is first the rational quadratic B-spline of its arc.
  Caps keep their names across distance and plane ends, so switching renames nothing.
- A plane along the direction is `EndAlongDirection`, ends that meet or cross within the profile
  `EndsCross`, a height past `MAX_SIZE` `TooLong`.
- `extrude_along(plane, regions, extent, direction, feature)` sweeps along a slanted direction:
  heights and offsets stay measured square to the sketch (each point moves by the direction scaled
  to rise one unit per unit of height), so caps are the profile shifted; `heights_along` gives a
  target plane's heights likewise. A line's side is the plane through it and the direction; a
  circle's, ellipse's or spline's an `Extrusion` along it (pcurves stretched by the direction's
  length per unit height; a square circle keeps its `Cylinder`). A direction in the sketch plane is
  `DirectionAlongSketch`.
- `extrude_tapered(plane, regions, extent, angle, feature)` (`taper.rs`) offsets each loop's pieces
  to their left (inward, so a positive angle draws in) by `tan(angle)` times the height from the
  sketch plane clamped into the extent: one-sided extrusions taper from the profile as drawn, ones
  spanning the sketch plane taper both ways (two side faces per piece, middle ring shared). Lines
  sweep planes, arcs and circles cones about their own centre; a spline, ellipse or elliptical arc
  (`profile::Course`) sweeps a ruled `BSplineSurface` between two cubic rows through its exact
  offset at the segment's two heights (`taper_bent.rs`, nodes graded to `ROW_TOLERANCE`), long
  enough at either end to hold the corner where a ray carries it past the curve's end (a drawn-out
  taper at a convex corner); each ring edge is the course's fitted spline at its level, its
  sense its own, since a curve cut at one level is not reversed at another. Corners are re-met at
  each level (`profile::offset_courses`), straight where both pieces are lines or tangent, else an
  `IntersectionCurve` through `JOINT_SAMPLES` levels. Below `STRAIGHT_TAPER` it is `extrude`.
  Errors: a loop that is one whole spline or ellipse `TaperedUnsupportedCurve`, a slanted end
  `TaperedTiltedEnd`, `MAX_TAPER_DEGREES` or steeper `TaperTooSteep`, a piece used up, an arc
  shrunk to nothing, corners no longer meeting, a loop turned over or loops crossing at a cap
  `TaperCloses`.
- `extrude_tapered_along(plane, regions, extent, angle, direction, feature)` is the same sweep
  slanted like `extrude_along`: every section parallel to the sketch is the square taper's section
  slid along the direction, and the taper is measured from the direction, the profile stepping in
  by `tan(angle)` for each unit travelled along it (`tan(angle)` times the direction's length per
  unit of height). Square to the sketch that is the ordinary taper; slanted, a wall running along
  the lean drafts by the angle from the direction and one facing it by about the angle times the
  lean's cosine (the offset is measured in the sketch's plane, as the slid sections need). Lines
  sweep planes through the line, the direction and the step in; an arc or circle sweeps an oblique
  circular cone, exactly a rational quadratic `BSplineSurface` ruled between its circles at the
  segment's two heights (`taper_bent::leaning_cone`, whole turn in four quarters, the seam at a
  circle's start or opposite an arc's middle); splines and ellipses keep their ruled rows, lifted
  along the direction. It refuses what the square taper refuses, a direction in the sketch plane
  being `DirectionAlongSketch`; below `STRAIGHT_TAPER` it is `extrude_along`.
- `extrude_flared(plane, regions, extent, flank, feature)` is the same sweep with the profile
  drawing in by `1 / tan(flank)` per unit of height, so the sides lean `flank` from the sketch
  plane instead of from its normal: a draft of a thin wall's broad faces, where the angle is
  small. `flank` below `MIN_FLANK_DEGREES` or not under a right angle is `FlankOutOfRange`.
- `wrap_regions(plane, regions, surface, feature)` (`wrap.rs`) wraps a plane's regions onto a
  cylinder or cone by its unrolled form, for a split face's tool; other surfaces are
  `NotUnrollable`, a plane not running along the axis `AcrossAxis`. Distance along the axis becomes
  distance along the slope (from the middle of the curves' reach), distance across it becomes arc
  length round the surface at that slope distance (a rectangle keeps its area on a cone); the
  plane's side of the axis stays in front, so a decal is never mirrored. Curves reaching the apex
  are `PastApex`. The result is an extrusion's topology between coaxial copies of the surface
  offset a quarter of the least radius inside and outside it (seam opposite the outlines): each
  piece's side is a ruled spline surface, cubic along the curve at stations at most `STEP_ANGLE`
  apart, overhanging both copies by `WALL_OVERHANG`; rims are `IntersectionCurve`s of side and copy,
  every pcurve fitted, and a closed piece (a circle) is halved first since a periodic side cannot be
  intersected reliably. Outlines within `OVERLAP_GAP` of a full turn are `BeyondFullTurn`; a piece
  needing more than `MAX_STATIONS` `TooIntricate`.
- `wrap_regions_within(plane, regions, surface, Some(WrapBand), feature)` is the same with the
  copies at chosen normal distances instead of a quarter of the radius: `WrapBand` holds an `inward`
  and an `outward` distance (positive, `UnusableBand` otherwise) from the unrolled surface towards and
  away from its axis, the wrap's start and end caps lying at the one the sketch's side faces. An
  inward distance leaving no radius is `ReachesAxis`. The document's emboss builds its raised or
  recessed material with it. `WrapBand::leaning(angle, WrapNarrowing)` drafts the walls
  (`wrap_lean.rs`): the outline keeps its drawn size on the surface and at a normal distance `d` is
  the outlines' loops offset to their left by `tan(angle) * d` (`Outward`, narrowing away from the
  axis) or `-tan(angle) * d` (`Inward`), one signed offset for the whole band so the wall leans
  one way through the surface. Each loop's courses are offset with `offset_courses` as
  `extrude_tapered` does (corners mitred, `Course::at` giving the point of a course at a share of
  its length, a trimmed spline's through its offset curve), then each piece's row at a copy is the
  offset course sampled at the same shares as the stations; the wall is ruled between the two rows
  extended by `WALL_OVERHANG`, so it meets each vertical edge's line exactly. The offset is made in
  the unrolled surface, so a wall running along the axis leans by exactly the angle and one running
  round by the ratio of the radii at its top and the surface more or less. An angle of
  `MAX_TAPER_DEGREES` or more, or negative, is `DraftOutOfRange`; an offset that uses a piece up,
  turns a loop over or makes loops cross at either copy is `DraftCloses` naming the pieces' sketch
  entities. Below `STRAIGHT_TAPER` it is the straight wrap.
- `wrapped_stand(plane, regions, surface, at)` (`wrap.rs`) gives where a sketch point lands on the
  surface the same regions wrap onto (the reference of their reach included) and the unit normal
  there pointing away from the axis, for the emboss's depth arrow; the errors are the wrap's.
- `wrap_chain(plane, curves, surface, solid, faces, feature)` (`wrap_cut.rs`) builds the tool that
  cuts the chosen faces along one open chain wrapped the same way (`NotOneChain` otherwise). Ends
  inside the faces' reach are carried straight on until they leave it (`EndRunsRound` when one runs
  round a whole face). The cut is drawn in a window of the unrolled surface one turn wide: starting
  on the seam all chosen faces share, else (no face runs right round) in the gap common to all, the
  window then narrower than a turn; `NoSeamPlace` when neither exists. Every turn of the chain is
  folded into the window (shifted back by whole turns: a translation on a cylinder, a shear on a
  cone, arcs and ellipses then rational splines), at most `MAX_TURNS` turns. Regions inside are
  coloured two ways across the chain (`CrossesItself` when inconsistent) and the side left of the
  chain walked from its first end is wrapped (`wrapped`). A full window's edges both lie on the
  seam, so a choice whose regions meet across it at the same height is refused and the other side
  tried, then a window starting at an angle the chain never reaches; else `ClosesRound`. A
  selection of no region or all of them is `Misses`. The tool's faces along the window's edges
  coincide with the seam, so the cut adds no edge there.
- `sweep(plane, regions, path, SweepOrientation, feature)` (`sweep/`) sweeps regions along a path of
  `PathSegment`s (curve, range, the caller's key): valid or a `PathSweepError`, whose path errors
  name segments by their index in the input (`segments()`) and which wraps `SweepError` for the
  profile's. `path.rs` chains segments by their ends (`Branches`, `Apart`, `SegmentTooShort`;
  `chained_path` hands that ordering out alone, each leg's curve turned to run along the walk and
  its input index, at the pipe's tolerance, for a curve pattern along edges),
  walks an open chain from the end nearest the profile plane (then nearest the profile's middle),
  and opens a closed one where it crosses the profile plane nearest the profile's middle, splitting
  that segment (`ClosedPathMissesProfile` when it never crosses), walked so it leaves along the
  plane's normal. Ellipses become rational splines and intersection curves interpolated ones. The
  profile is carried by a placement starting where it is drawn: `Square` keeps its angle to the path
  (rotation-minimising), `Parallel` only translates it; the path must leave the plane by
  `LEAST_RISE` (`StartsAlongProfile`). A segment may wind about an axis
  (`PathSegment::winding_about`, a `WindingAxis`; a helix's turns do): kept square, its leg carries
  the profile by the screw motion along it (`stations::winding`: turned about the axis by the
  angle the path point has gone round, unwrapped step by step, then moved so the path's start lands
  on the path point), so a profile keeps its place against the axis (a Frenet frame, which a
  rotation-minimising one would drift from by a turn's worth of torsion), and consecutive legs
  winding about the same axis join without a corner check. Such a leg is fitted like a spline and
  checked for folding from consecutive stations (`fold_check`: every profile sample must advance
  along the profile's normal by `FOLD_MARGIN` of the path's step, else `ProfileTooLarge`, a profile
  reaching the axis); turns too close for the profile are `CrossesItself`.
- Each path segment (a leg) is a ring of side faces, one per profile piece; joints are sections of
  the profile shared by the legs either side; an open path has extrude's start and end caps and
  their names. A line leg is an extrusion along it (`side_surface`); a square arc whose placed
  profile holds the arc's axis within `MERIDIAN_SLACK` takes revolve's surfaces (`Frame::turning`,
  `prepare`, `surface_of`: plane, cylinder, cone, torus, `Revolution`); a parallel arc or spline
  is the exact tensor product of the piece's spline and the path's (`sliding_surface`); a square
  spline, or an arc the profile leans to, is fitted (`stations.rs`): the pieces' control points are
  carried by the frames at stations doubling from `STATIONS_PER_SPAN` a span until the cubic rows
  hold the frames halfway between within `FIT_TOLERANCE`, at most `MAX_STATIONS` (`TooIntricate`),
  frames along a spline rotation-minimising by double reflection. Edges along a leg are lines,
  circles about the arc's axis, the path's spline translated or the stations' trajectory, so each
  is exactly a boundary of its faces.
- Joints within `SMOOTH_TURN` continue the placement. A parallel sweep takes any corner as it comes
  (the profile only translates). A square sweep mitres a corner between two lines: the profile
  turns by the corner, the section is it projected along the incoming line onto the bisecting
  plane (extrude's tilted `Cap`), refused as `CornerTooSharp` past `MOST_MITRE_TURN` or when the
  mitre reaches either line's far end; any other corner is `Corner` (rounding the path in its
  sketch is the fix). A closed path must bring the profile back within `FIT_TOLERANCE`
  (`ClosedPathTwists`; a planar one always does), the last fitted row then made the first exactly;
  one whole-arc leg is revolve's full turn (flat pieces annuli, sections seams).
- Folding: a square sweep checks the motion's Jacobian `(1 − κ·r)(T·n) + (κ·n)(T·r)` at each
  leg's start and every station for every profile sample, which must keep the start's sign above
  `FOLD_MARGIN` (`ProfileTooLarge`: the profile reaches the bend's centre); a parallel sweep must
  keep rising by `LEAST_RISE` along every leg (`TurnsAlongProfile`), which also makes it never cross
  itself. A square sweep of more than one leg or with a fitted leg runs `find_crossing` after
  validating (`CrossesItself`; inconclusive passes) when the path has several legs or its leg bends
  freely (`bends_freely_along`: not a line or a meridian arc, whatever the shape). Guide rails and
  round corners are roadmap entries.
- `SweepShape::law` (`ShapeStop { fraction, twist, scale }`, empty by default so a sweep without
  one is exactly the even sweep below) is a table of waypoints: knots at the start (no twist,
  scale 1), each row and the end (`twist`, `scale`), the twist and scale smooth through them as
  monotone cubic Hermite splines (`smooth_slopes`, Fritsch-Carlson, linear for two knots or knots
  on a line): a corner of the law would not fit the stations' interpolating spline within
  `FIT_TOLERANCE` before `MAX_STATIONS`, failing `TooIntricate`. Rows must lie strictly between 0
  and 1 and increase (`ShapeLawOrder`); a closed path still refuses an end scale, and a row's scale
  is held to `Similarity::scaling`'s range (`UnusableShape`).
- `sweep_shaped(plane, regions, path, (SweepOrientation, SweepShape), feature)` twists and scales
  the profile along the way (`sweep` is it with `SweepShape::NONE`). `SweepShape { twist, scale }`
  (radians in all, end scale; a non-finite twist or a scale outside `Similarity::scaling`'s range
  is `UnusableShape`) becomes a `Shaping`: at each station a `Similarity` scaling by
  `1 + (scale − 1)·f` and turning by `twist·f` about the line through where the path's start meets
  the profile plane along the plane's normal toward the travel (positive is counter-clockwise
  looking back along the path), `f` the fraction of the path's length travelled (`Curve::length`),
  applied before the rigid frame (`stations::shaped`). Every leg is then fitted (`shaped_motion`:
  lines by `sliding` translation, arcs by `rotating`, windings, splines rotation-minimising; at least
  `Shaping::stations_for` stations, one per `STATION_TURN` of twist), the placement chained by each
  leg's rigid `Stations::finish`, sections `Section::Placed(Similarity)` (scaled ones mapped by
  `Curve::mapped` with its parameter stretch) and the end cap `Plane::mapped`. A sharp corner
  between lines is `ShapedCorner` (no mitre). A closed path cannot scale (`ClosedPathScales`); one
  bringing the profile back turned within its plane is `ClosedPathTwists { turned }` with the angle
  about the travel (`turned_by`, none when tilted), and a turn within `CLOSING_SLACK` is planned
  once more with the twist less it (`Closing::Corrected`, accepting `FIT_TOLERANCE` plus twice the
  slack times the profile's reach), so a closed path out of one plane closes once the twist brings
  the profile back, the error giving the angle to type.
- `pipe(path, PipeSection, bend, up, feature)` (`sweep/pipe.rs`) is `sweep` of a section it
  builds: `PipeShape` round, square or equilateral triangle, centred on the path, with an inner
  outline `wall` inside for a hollow pipe (entities 1 up for the outer outline, `curves()` more for
  the inner, so the region is the depth-0 ring), placed square to the path's first tangent with
  `up` (rejected from the tangent, falling back to Z, X, Y) as its y axis so flat sides lie along
  the path's plane. It chains the path (`path::ordered`, the walk without orienting to a profile)
  and, for `bend` above zero, replaces each corner between two path curves of any kind turning
  more than `SMOOTH_TURN` (`bend.rs`). When both curves lie within `LINEAR_RESOLUTION` of the plane
  of the corner's two tangents (sketch curves, flat edge chains), the bend is the arc of that
  radius tangent to both, so a round section sweeps it as a torus: its centre lies the radius
  inside both curves (the side the corner turns to), found by Newton on the two curves' parameters
  from where the chord `bend · tan(turn / 2)` from the corner meets each (exact for two lines),
  held within their ranges. Otherwise the bend is a cubic Bézier from the points at that chord,
  tangent to both curves, its handles a circular arc's for the turn between them, swept fitted.
  The curves are cut back to the bend's ends (a curve used up exactly is dropped, more than its
  length, or no tangent arc within the curves, is `BendTooLong`; a turn past `MOST_MITRE_TURN`
  `CornerTooSharp`); bends are keyed `naming::path_bend` of the two curves' keys. Sweep errors
  come back naming input segments (`Rounded::remapped`), a fold on an inserted bend as
  `BendTooTight`; a wall leaving no inside is `WallTooThick`. With `bend` zero, corners touching
  an arc or spline are left to the sweep (`Corner`).
- `pipe_stand(path, bend, up)` walks the same chain and returns the `PipeStand` the app's value
  arrows stand on: the section plane `pipe` places (from the rounded chain, else the unrounded one)
  and the first `PipeCorner` turning above `SMOOTH_TURN` and up to `MOST_MITRE_TURN`, found whether
  or not `bend` rounds it. Its `middles` are `BendMiddles::AlongBisector` between two lines;
  where an arc, spline or edge curve meets the corner they are `Sampled`: the corner at radius zero,
  then the middle of the bend `bend::rounding` makes at `BEND_SAMPLES` radii up to the widest the
  shorter leg leaves room for, and at `bend` itself, radii it cannot round left out. It needs no
  section, so it works for sizes `pipe` refuses.
- `loft(profiles, apex, LoftSkin, feature)` (`build/loft/`) passes a solid through
  `LoftProfile`s (a plane and one `Region`, refused as `Holes` when it has any), closing to `apex`
  when given: valid or a `LoftError`. `rings.rs` turns each profile's outer loop to run
  counter-clockwise about the way the loft runs there (towards the next centre, from the previous
  one at the last; a plane within `LEAST_RISE` of that way is `AlongProfile`, centres within the
  tolerance `Coincident`), then matches counts: every profile is split to the most pieces any has,
  its longest span halved by parameter again and again, except that a lone circle or ellipse is
  split evenly starting at the point facing its neighbour's first vertex. From the first profile
  with the most pieces outward, each neighbour is turned (cyclic shift) so corresponding vertices
  lie nearest about their centres. `skin.rs` makes each column of matched pieces compatible in
  homogeneous coordinates: Bezier segments extracted, degree raised to the column's highest, the
  union of normalised breakpoints inserted, each segment reweighted to end weights 1 so every
  vertex and joint has weight 1. `Ruled` (and any loft of two rows) is a spline surface linear
  across each pair of neighbouring rows, its edges along the vertices straight lines and the
  profile edges between legs shared; `Smooth` interpolates every column through all rows at
  chord-length stations of the centres (degree up to 3), its edges along the vertices are the
  surfaces' u-start sides, and inner profiles leave no edge. Profile edges are each profile's own
  curves over the pieces' ranges; an apex is a pole row and one vertex. Faces are
  `FaceName::lofted` of the first profile's piece, part and leg (`kernel-naming.md`), caps are
  start and end caps of the first and last region keys. Sides running into each other are refused
  by `find_crossing` after validation (`CrossesItself`). At most `MAX_LOFT_PROFILES` profiles,
  `MAX_SPANS` pieces a profile and `MAX_SEGMENTS` segments a column (`TooIntricate`). Rails, a
  centreline and curvature-continuous or face-tangent ends are roadmap entries.
- `loft_through(profiles, apex, (LoftSkin, LoftEnds), feature)` closes and squares ends (`loft` is
  it with `LoftEnds::OPEN`). `closed` (at least three profiles, `TooFewToClose`; no apex,
  `ClosedWithApex`) orients every ring by the central difference of its neighbours' centres
  (`closed_travel`), repeats the first ring's curves as a last row with the closing chord among the
  stations, wraps ruled legs back to row 0 and runs one smooth leg through all with equal end
  slopes (the quadratic through the last, first and second rows, so the closing profile is passed
  smoothly), shares row 0's edges between the last and first legs (`Loft::wrapped`) and has no
  caps. `start` and `end` weights (finite, above zero, else `UnusableWeight`; smooth only,
  `SquareOnRuled`; never on a closed loft or toward an apex, `SquareOnClosed`, `SquareAtApex`) leave
  that end square: columns are interpolated cubically with end derivatives (`skin::hermite`: the
  stations as interior knots, the second and last-but-one control points from the slopes, a
  tridiagonal solve), a square end's slope the ring's oriented normal times the weight times the
  centres' total chord length, a free end beside it the quadratic through its three nearest rows
  (the chord for two). A two-profile loft with a square end is one cubic leg (`Leg::ruled` false, its
  edges along the vertices the surfaces' sides).
- `heights(plane, regions, target)` gives the least and most signed height of a target plane over
  the profile, to tell a plane ahead from one behind or across.
- `next_face(solid, plane, regions, reversed)` casts rays from the regions' triangle centroids
  (about `RAY_SAMPLES`, spread by area) and from the corners around each solid vertex projecting
  into a region (`VERTEX_NUDGE` of the profile's size away, at most `MAX_VERTEX_RAYS`, so a small
  boss between centroids is met) to the first crossing, grouping faces met by plane (coplanar
  fragments are one face): several groups `SeveralFaces`, one curved face `Curved`, else the plane
  with its outward normal and whether the rays enter. Undecided rays are skipped; none decided is
  `Undecided`, every ray missing `Nothing`, some `Partly`. `next_face_along(solid, plane, regions,
  direction, reversed)` casts the same rays along a slanted direction, the solid's vertices carried
  back to the sketch along it for their corner rays; a direction in the sketch plane is
  `AlongSketch`.
- `stop_at_body(tool, body, plane, regions, reversed, far)` cuts a sweep made to `far` back to
  where it first meets a body: it classifies up to `MAX_START_PROBES` points just ahead of the
  profile (all outside entering, all inside leaving, else `Straddles`), takes the difference with
  the body when entering or the intersection when leaving, and keeps the shells whose mesh reaches
  back to the start plane (`Solid::shell_spans`, `keeping_shells`, which renumbers and keeps every
  name). A void shell is `Enclosed`, a kept shell reaching `far` `PassesBeside`, nothing kept
  `Nothing`. Spans and `far` are heights square to the sketch, so a tool swept along a slanted
  direction (`extrude_along`, `extrude_tapered_along`) is cut back the same way.
- `stop_past_body(tool, body, (plane, regions), travel, far)` is its mirror: it cuts a sweep made
  to `far` back to where the profile last leaves a body, each part of the end on the body's far
  side along `travel` (the signed sweep direction, slanted or square). Rays from the regions along
  `travel` all missing the body are `PassError::Missed` (a body behind the sketch included), some
  missing `PassesBeside`. Then the shells of the tool less the body that reach `far` are the part
  past the body; one also reaching back to the start plane passes beside it (`PassesBeside`), none
  is `Unpassed`, and the tool less that part is the result: before, inside and between the body's
  lumps, so it is one shell from the start wherever the profile meets the body, and curved far
  faces are followed exactly, the cut being the body's own faces. The difference shares the tool's
  sides, which booleans take as coincident.
- `stop_turning_at_body(tool, body, plane, regions, axis, turn)` does the same for a revolve turned
  one-sided by `turn` (short of a full turn): the profile leaves its plane along the normal times the
  turn's sign, negated for a profile right of the axis (as `revolve` reverses the axis), so the start
  probes are as `stop_at_body`'s; shells are measured by arc from the start half-plane (angle about
  the axis, wrapped at the middle of the unswept gap, times radius, `Solid::shell_spans_by`),
  ignoring points within `AXIS_CLEARANCE` of the profile's size of the axis. A kept shell must reach
  back to the start and stop short of the end cap (`PassesBeside` otherwise).
- `stop_turning_past_body(tool, body, (plane, regions), axis, turn)` is `stop_past_body` for such a
  revolve, its shells measured by arc as `stop_turning_at_body`'s (`Turning::spans`): the shells of
  the tool less the body reaching the end cap are the part past the body and the tool less them is
  kept. A shell of them also reaching back to the start means part of the profile turns without
  meeting the body: `Missed` when the tool and the body do not meet at all (an intersection tried
  only then), else `PassesBeside`. None reaching the end cap is `Unpassed`: the body covers the
  turn's end, so the profile, starting inside it, is still inside it a full turn round. There are
  no rays, since a turn short of a full one sweeps all round the axis.

- `move_end(tool, (plane, regions), onward, shift, grow, feature)` moves the end of a tool cut back
  by `stop_at_body`, `stop_past_body`, `stop_turning_at_body` or `stop_turning_past_body` by
  `shift` (a rigid translation along the sweep or a rotation about the revolve's axis, always the
  forward move): growing joins the tool to a copy
  moved forward (`pattern::placed_once`, the copy's faces named as the pattern copy `[0, 1]`, so no
  name repeats), shrinking intersects it with a copy moved back. The tool keeps its start; the
  result is one shell and covers every start probe (`EndMoveError::Detached` otherwise: the move is
  longer than the tool in places, growing would leave a gap and shrinking would cut the tool away
  from the profile). Sides of a straight prism or a revolution coincide with themselves under
  the move, a tapered side does not, so callers refuse a taper.

# Booleans (`boolean/`)

- `boolean(first, second, BooleanOperation)`: valid or a `BooleanError`, never a bad solid
  (`Empty` when nothing is left). Phases: `imprint.rs`, `faces.rs`, `select.rs`, `heal.rs`,
  `assemble.rs`. Candidates come from a tree of face boxes (`box_tree.rs`, also used by
  `find_crossing`). Face boxes (uv and the 3D box from it) are widened by `PCURVE_TOLERANCE`
  through the slowest surface speed, since pcurve samples can fall that far short of the edges.
  A torus face is widened towards a row where its tube meets the axis (major radius at most the
  minor, `Torus::rows_on_axis`) only when that row lies more than twice the widening away
  (`AXIS_ROOM_TAKEN`), and otherwise not at all, so its window ends at its own row or keeps at
  least half that row's ring: never near the axis, where the rows shrink to a point and the tube
  crosses itself. A rim fillet of 2 mm over upright corners of 2.0001 mm makes a torus of major
  radius 1e-4 tangent to the straight rim's cylinder along the joint, whose top row the widening
  (5e-5 radians) took onto the axis; the tangent joint, marched from there, started with a tangent
  of noise and its nodes strayed up to 2e-6 off the joint, where the surfaces touch within 1e-12,
  so refining it never settled (`Unrefined`, `TooManyNodes`). Windows ending at a ring within a
  few resolutions of the axis failed alike (1.0001 mm corners under 1 mm; 2.000002 mm corners with
  the window stopped halfway to the axis, a ring of 1e-6), while one ending at the face's own row
  or crossing well past the axis did not; corners from 2 to 2.01 mm all round
  (`the_top_rim_of_an_upright_box_rounds_over_corners_a_hair_larger_than_the_fillet`).
- Operands whose enclosing boxes (edges, vertices, plus the uv patch box of each doubly curved
  face) lie more than ten times the resolution apart skip the pipeline (`apart.rs`): a union is
  `Solid::beside`, a difference the first solid, an intersection `Empty`; only when the pipeline
  would change nothing: no edge between two faces healing would merge, no vertex of exactly two
  edges between the same faces, no edge name repeated across both operands.
- Snapping (`snap.rs`): a face of the second operand within `LINEAR_RESOLUTION` of a face of the
  first but more than `SNAP_FLOOR` (1e-9) off it is moved along its normal onto it before imprinting:
  a plane parallel to a plane, a cylinder whose axis runs along a plane it nearly touches (radius
  set to the axis's distance), a cylinder on another's axis (radius set to the other's), a plane
  meeting a cone in rulings through its apex (`|n·axis| <= sin α`) onto that apex
  (`apex_growth`). Of several candidates the nearest wins, and one within `SNAP_FLOOR` leaves the
  face where it is. A plane passing a resolution or less from the apex is taken by `plane_cone` as
  passing through it, and the two rulings it returns stray from the true section (a hyperbola
  turning round the apex) by the apex's height over `spread · sin(opening)`, which can be well past
  the resolution: a cylinder's cap 9.6e-7 from a cone's apex (survey seed 4207) had its rulings
  1.76e-6 from where the cap's rim crosses the cone, so they were never split there, dangled and
  were dropped, and the union failed `NonManifold` while the intersection came out `Empty`. Moved
  onto the apex, the plane meets the cone in exactly those rulings.
  `shell::snapped` builds the moved solid as the shell's inner solid with those offsets (neighbours
  follow, vertices settled to `SNAPPED_RESIDUAL` rather than the shell's hundredth of the
  resolution, which would leave edges where they were; every name kept). So offsets each within the
  resolution never compound past it: a block 8.3e-7 behind a plate's back and 6.2e-7 above its top
  had its corner 1.03e-6 off the plate's edge, neither pooled with it nor apart. Offsets up to
  `SNAP_FLOOR` count as exact; past the resolution faces are apart and nothing moves. Before that,
  a cylinder of the second operand parallel to one of the first, its axis more than `SNAP_FLOOR`
  and at most `SIDEWAYS_REACH` (four resolutions) beside the other's and its radius close enough
  for the walls to come within the resolution, moves the whole second operand sideways onto that
  axis by one translation (every such pair must ask for the same one), as does a cone of the second
  operand whose apex lies more than `SNAP_FLOOR` and at most the resolution off a plane of the first
  meeting it in rulings, moved along the plane's normal onto it (`apex_onto`, the first operand's
  plane cannot move); the radius is then matched
  by the offset above. Four resolutions, not one: axes 1.5e-6 to 4e-6 apart leave a crescent at
  most that thick whose walls lie within the resolution of each other over much of the round,
  which imprinting cannot split cleanly (`NonManifold`, `Open`), while a shift that small is
  invisible. The shift is dropped when it would take any face pair the offsets above would join
  (`contacts`) out of the resolution. When snapping fails or its boolean fails, the operands as
  given are combined; an `Empty` or cancelled snapped result stands.
- Each operand pair is combined with overlap cuts judged at the piece's middle and, only when that
  fails for every pair, again judged along it (`OverlapCuts`, below); the error reported is the
  first of the operands as given.
- What no tool touches is carried rather than rebuilt, so work follows the size of the contact: a
  face's loops with unsplit, unshared edges and vertices no cut or other loop reaches keep their
  pcurves and skip tracing and refitting, except a coedge whose edge's one piece no longer spans
  the edge's interval, which is refitted on the piece (`keeps_its_interval`): a piece shorter than
  the resolution at an edge's end is dropped and its vertices joined, so the piece before it ends
  that far short. Filleting every straight edge of a boss on a block, the concave fill's section
  arc at an upright's foot meets the upright fillet's tangent line 9.8e-7 short of its end, and the
  untouched fill face kept the arc's old end parameter, settled (`PcurveEnds`). A fragment with an
  edge whose box misses the other solid's extent is outside without sampling; coedges reaching
  assembly with the operand's own edge, surface, sense and pcurve go to the `Plan` as
  `PlanPcurve::Settled`, skipping geometry validation (`SolidBuilder::settle`). A quiet loop or a
  passed-through face's loop reaching assembly whole (every coedge settled, in the operand loop's
  order) is a carried loop (`Provenance::carried_loops`), whose winding and place in its face are
  not checked again; quiet loops are not untangled against each other, only the traced loops
  against everything (`untangle_beside_carried`), and a carried loop's segments are made only when
  a traced loop's box reaches it. A kept face with its operand face's sense keeps that face's side
  (`Provenance::keeps_side`), so a result of one shell meshes only its faces with a loop not
  carried, for triangulation, rather than the whole shell for its volume, and of a plane given a new
  loop only the outer loop, the new loops and the carried loops beside them (`kernel.md`); results
  of more shells are meshed and placed whole. `Input::with_carrying(.., false)` runs the full
  pipeline; `carry_tests.rs` compares the two, and `work_follows_the_contact_rather_than_the_body`
  bounds by `tally` (faces meshed for validation, loops checked, coedges untangled, box tree nodes)
  the 64th hole of a plate within a tenth over the first and a union with one of 32 separated
  blocks within twice one of 4, and holds each hole to one face meshed whole (its wall) and the
  same few loops meshed whatever came before (the wall's, and the top's and bottom's outer loops
  and its rims), where the full pipeline meshes the whole body. While carrying, an edge of the
  first operand is searched for pooled points to split at only when its box comes within two
  resolutions of the box of the points the first operand does not own (`Splitters`): the second
  operand's vertices and every point where the operands meet are pooled after the first operand's
  vertices, so they are exactly the pool's later points, and a point farther from the edge's box
  than the resolution cannot stop on it. The 144th hole of a block searches along the drill's three
  edges rather than the 444 of body and drill
  (`drilling_searches_the_pooled_points_along_the_drills_edges_alone`,
  `tally::measure_searched_edges`); the full pipeline still searches every edge. Face boxes,
  classifiers, quiet loops' areas, the depth gate of sharpening (a fragment's box and perimeter),
  grouping's hole boxes and untangling's reach of a carried coedge read the boxes, lengths and
  shoelace sums each pcurve and edge holds (`kernel.md`) rather than their samples and curves: a
  quiet loop's area is the sum of its pcurves' shoelace sums and the joins between them
  (`TracedLoop::swept_area`; traced loops keep the polygon's), and a plan edge carried whole (the
  operand edge's one piece over its whole interval) takes the operand edge's box
  (`Plan::bounded_edge`). So each hole of a plate reads the samples and boxes the curves of what it
  reaches alone: 11,101 samples and 61 curve boxes for every one of 64 holes, against 25,496 and
  133 for the first and 546,758 and 1,078 for the 64th before, and the full pipeline's 467,825
  and 2,523 (`drilling_reads_the_samples_and_edge_boxes_beside_the_drill_alone`,
  `tally::measure_visited_samples`, `tally::measure_boxed_curves`). `Plan::build` finds each edge's
  users once for merging, naming and shells, finds coincident vertices through a sorted cell
  index rather than a map of cells, and names vertices only for edges whose names repeat.
- Shells of a many-lump first operand that the second does not reach are left alone
  (`unreached.rs`): shells are grouped while their boxes (edges, plus doubly curved faces' patch
  boxes) lie within ten resolutions of each other, so a void goes with its lump, and the groups
  whose boxes reach the second operand's enclosure go through the pipeline alone. The rest is placed
  `beside` the result unvalidated (their volume and placement were validated and nothing came
  near), a difference with nothing left is that rest, an intersection drops it. Only when the
  pipeline would change nothing there: the rest is settled as `apart.rs` asks, and no edge name the
  plan held before it disambiguated is the rest's (so names the full pipeline would tell apart by
  `between_at` or `occurrence` still go through it). Any other failure of the reached part runs the
  whole operand.
- Imprint: vertices within `LINEAR_RESOLUTION` are pooled; every edge and face-face branch is split
  at the pooled vertices on it. Where two branches of one face pair cross (sections meeting where
  the surfaces touch: tori whose equators touch, a torus and its copy turned a little, whose
  equators cross the meridians in the plane of the turn), the crossing inside both faces is pooled
  too (`branch_crossings`), so both branches split there and tracing has a vertex to turn at. An
  edge lying on a face is split where a branch between that face and one of the edge's own faces
  crosses it (`overlaps_crossing_branches`, tangent meetings left out): a torus's meridian seam
  beside its copy shifted 1e-5 along Y stays 6e-12 from the copy, changing side at the top and
  bottom circles by less than any tolerance, and the circles crossing it unsplit left a loop that
  could not be traced (`Split`). An edge found lying on the other solid's surface that passes from
  one side of it to the other (at least `CROSSING_SIDE`, half the resolution, off at one end,
  `CROSSING_FLOOR`, a tenth, at the other, and changing side once, `shallow_crossing`) crosses it at
  a shallow angle instead: it is split where it changes side, where the faces' own intersection
  meets it, and is no overlap (a plug's rim 1.5e-6 off its bore's axis would be split where it came
  within the resolution, far from the walls' crossing). A piece of an edge lying on a face is a cut
  of it when its middle lies strictly inside the face, unless the edge only lies within the
  resolution's band of a face its own faces meet elsewhere (`met_elsewhere`): every face of the edge
  differs from that face's surface, runs along it (normals within `ALONG_SINE`), and meets it in
  branches, one passing through an end of the piece and none through its middle. A torus's seam on
  its equator, beside its copy turned 3e-4 radians, starts where the equator sections cross it and
  drifts 8.7e-4 from them while staying 2.6e-7 from the copy; cut, it left a sliver whose edge four
  fragments used (`NonManifold`). A plug's seam running beside the line where its wall crosses its
  bore's meets no branch at its ends and stays a cut, so the twin strips below decide it. The
  middle's rule is `OverlapCuts::AtMiddle`; on the retry a piece cuts when some of `INSIDE_SAMPLES`
  lies strictly inside and none outside (`WhereverInside`: a crescent rising past the resolution
  only near its end, a plug 1.1e-6 off its bore's axis). The middle stays the first rule, since a
  whole rim rising past the resolution in one bulge beside coincident walls must not cut. A branch
  piece is kept when no sample along it lies outside either face and some sample lies strictly
  inside each (so a piece a micrometre or two long still cuts); a piece no longer than twice the
  resolution is kept when no sample lies outside either face, as is one running within the
  resolution along an edge piece with the same end vertices when one of its two faces is bounded by
  no such edge (`cuts_beside_edge`; three plates turned about their shared edge each have their own
  edge there, and the kept piece, joined to another shell's edge, left a face that could not be
  divided, so a pattern of them failed as `Split` instead of keeping separate shells), which it then
  joins (a cylinder's cap meeting a block's bottom in a chord 2.9e-6 long along the block's edge,
  where the cap crosses that edge 1.4e-6 inside its rim: dropped, the bottom had no cut to turn
  along the edge's piece between the cap and the rim, and the result was `Open`). A longer piece no
  sample of which lies strictly inside a face is still kept when it runs along no one edge of that
  face and its middle lies exactly inside (`cuts_within`): a frustum's cap taking a triangle 3.6e-6
  by 3.8e-6 by 2e-6 off a void's corner stays within the resolution of one leg or the other all
  along its hypotenuse, and dropped, the result was `Open`. Pieces with the same end vertices and
  geometry within `LINEAR_RESOLUTION` (the bound validation holds edges to) are one edge, so an
  intersection along an existing edge and coincident faces need no special case; pieces a few
  micrometres apart stay two edges bounding a sliver. Pieces of two different edges of one operand
  stay apart (`pinched_apart`): a valid solid has such a pair only where it pinches, as two bores
  extruded from tangent circles meet in two coincident edges along the line where they touch, and
  joined into one they read as an edge used four times, so any cut or join beside the pinch failed
  as `NonManifold` there. A piece whose two vertices are joined through other pieces too short to
  keep and which is itself no longer than `PINCHED_PIECE` (four resolutions) is dropped
  (`pinched_pieces`), the pieces of its curve on either side meeting at the parameter of the vertex
  kept: two split points 1.2e-6 apart, one a tangent root, became one vertex and left a piece from
  it to itself that the trace walked into twice. Edges of the two operands crossing within the
  resolution meet the other solid's faces at points spread along the crossing, which can pool into
  two vertices a little over the resolution apart with a piece of each edge between them: when a
  piece of an edge of each operand, both no longer than `PINCHED_PIECE`, runs between the same two
  vertices and the edges carry on to different vertices at both ends (`crossing_edges`), the edges
  cross there, so the two vertices are joined before branches are clipped and the pieces between
  them are pinched. Kept as one shared piece, it was used by both faces of each edge: a holed
  block's edge leaving an extruded spline 1.8e-7 from its bottom edge, its vertices 1.4e-6 apart,
  made the difference `NonManifold`. A piece under the resolution long joins the two stops at its
  ends though the points themselves may lie farther apart, so once vertices are joined any piece
  ending farther than the resolution from its vertex moves that end along its curve to the point
  nearest the vertex, and a vertex still too far from some end moves to the middle of the ends
  meeting there (`bring_ends_to_vertices`): edges of two blocks passing 1.04e-6 apart, each holding
  one vertex of the pair the other's faces make, left one vertex that far from the second edge
  (`Invalid`). Every end of a vertex so moved then follows it to its curve's nearest point, even an
  end already within the resolution, and the move is repeated while some end lies farther, up to
  `CENTRING_ROUNDS`: two cylinders whose bottom rims cross within the resolution on the line where
  both bottoms meet (survey seed 2844) have four corners 2.1e-6 apart (each rim crossing the other's
  bottom, the walls' curve meeting each bottom) pooled into one vertex. The six curves through them
  pass within 9.8e-7 of one point, but a single move, with the ends already within the resolution
  left where the old vertex had them, put the bottoms' line 1.13e-6 off it (`Invalid`).
- Face tracing: a face with no cuts and no split edges passes through with its own loops and
  pcurves. Otherwise it is traced into loops from its boundary pieces and cuts; at each vertex the
  next edge is the first clockwise from the arriving one about the outward normal (at a pole, the
  mean normal of a ring around it); ties and cusps (`ANGLE_TIE`) are decided by chords at a common
  distance. A cut dangling into the face (its far vertex left only by its own reverse, not at a
  pole, where a seam ends so) bounds nothing and is dropped first, repeatedly (`without_spikes`): an
  edge of the other operand 1.7e-6 long, between where a fillet foot meets a torus exactly and where
  the tool's own marched corner lies, would otherwise have its spike taken as a loop of its own. A
  cut one traced loop walks both ways at one place in the domain bounds nothing and only ties two
  loops together (`bridges`, seams lying a period apart being left alone): it is dropped and the
  face traced again. A block's edge lying 1.4e-6 along another block's face, from where it enters
  that face to where it leaves past the face's edge, tied the hole a corner of the block cuts there
  to the face's outer loop (`Invalid`). The sign of a traced loop's area decides whether it is an
  outer loop or a hole (`group`), so before grouping a loop thinner than its coarsest pcurve
  tolerance (its area over its perimeter, times the slower surface speed at the middle of its uv
  box, `untangle::thickness`) has the coedges coarser than that thickness halved round after round
  (`untangle::settle_winding`), down to a tenth of the resolution; a loop still enclosing no area is
  refused as `Split`. A cylinder's cap meeting a frustum's wall in an ellipse that leaves the top rim
  and rejoins it 0.055 along, never more than 4.1e-5 below it, had both edges fitted from their ends
  alone at a tolerance wider than that, enclosing no area. A torus cutting a frustum's bottom rim
  so that the rim rises 3.1e-5 out of it for 0.08 (survey seed 6797) leaves on the torus a lens
  between its sections with the wall and the bottom, 4.7e-5 across; fitted at `PCURVE_TOLERANCE`,
  the wall section's single chord lay beyond the bottom section's bulge, the lens and its reverse
  swapped signs, the lens was taken for a hole of the torus and its reverse kept as the lens, and
  every operation was `Open` there.
- Traced pcurves are sharpened until they hold the face's shape (`untangle.rs`): coedges whose uv
  polygons properly cross (compared only where boxes overlap; a turn within `COLLINEAR_SINE` counts
  as none, so the two traversals of one iso-parametric edge never cross) are refined to half their
  tolerance, and a fragment whose depth (`trace::depth`) is under twice the tolerance of some
  coedge gets those coedges halved, round after round down to a tenth of the resolution, so a
  sliver or coaxial annulus narrower than `PCURVE_TOLERANCE` is sampled inside itself. A fragment
  whose area over perimeter is `DEEP_GATE` times its coarsest tolerance skips the depth scan.
- Selection: each fragment is classified against the other solid at up to `INTERIOR_POINTS`
  interior points, those farther from its polygons than its coarsest pcurve tolerance when any are
  (`interior_points`: scanning just inside a sphere's arc on a block's top, the polygon's chords
  stopped short of the arc, so one sample lay on the arc's far side and the fragment read
  `Ambiguous`) (`classify_fragment_point`; inside or outside wins over touching; inside and
  outside together, inside or outside beside a coincident sample, or coincident samples of opposite
  senses, are `Ambiguous`: a fragment only partly coincident was not split where the coincidence
  ends, and either class keeps or drops the coincident part wrongly; none occurs in the boolean
  tests, the aligned-contact surveys or random placement seeds 2 and 20 to 49). A sample
  is coincident only when exactly inside the coincident face (`SolidClassifier::exactly_inside_face`,
  no resolution band); one within the resolution of that face's boundary is decided by the
  thin-strip test and only failing that taken as coincident. A fragment whose samples only touch
  the other solid is decided at its deepest points (`trace::deepest_points`) by
  `SolidClassifier::side_of_touched_faces`: the sign of the offset along the outward normal of
  every face it touches, which must agree. A face whose surface passes through the point but which
  ends short of it (`exactly_inside_face` false) says nothing and is left out, so a strip one to two
  resolutions wide beside a coincident face (a block 1.5e-6 proud of a plate it is flush with
  behind) is judged by the face it stands off. Off the surface too, a touched face ending short of
  the point is left out whenever another touched face holds the point's foot exactly inside it
  (`TouchedSide::within`): beside a convex edge the point lies inside the plane of a face that
  ends there and outside the face it stands over. A hollow cuboid's edge skimming 6.7e-7 above an
  extruded spline's bottom edge (survey seed 4879) leaves on the bottom a triangle 1.3e-6 by
  3.8e-6 between the lines where the cuboid's two faces at that edge cross it, 2.4e-7 outside one
  face and inside the plane of the other beyond where it ends; both counted, the triangle read
  `Ambiguous` in every operation. A fragment every sample of which touches a face of
  the other solid lying within the resolution of it, exactly inside that face and with normals
  within `LYING_ALONG_SINE` (1e-2) of parallel (`lying_along`; the surfaces differ, so the sample is
  not coincident) is coincident with the sense of those normals: first, before the deepest points,
  when the other solid has a fragment bounded by the same arrangement pieces (`Twin::Matched`, as
  the strips between two cylinders' seams lying within the resolution of the other wall are),
  otherwise only when nothing else decides it. So cylinders of one radius or radii within the
  resolution whose walls cross beside their seams (an extruded plug 1e-5 to 2e-3 off its bore's
  axis square to its seams) drop or keep both strips together. A fragment decided only by lying
  along takes instead the class of a fragment of its own face decided otherwise across one of that
  face's seams no cut shares (`settle_across_seams`), since the surface runs on unbroken there: a
  torus turned 1e-4 radians against its copy leaves each a sliver between its equator seam, its
  meridian seam and the equator section, which lies along the other torus throughout, and taken as
  coincident the second's dropped while the fragments across both its seams stayed (`Open`).
  Faces that passed through share one class across unsplit edges no cut shares; one whose box
  misses the other solid's is outside. While carrying, fragments of one operand that share a
  piece of that operand's own edge which no cut shares and nothing was joined into
  (`own_unshared`) are one region (`Regions`, a union-find over every fragment of the operand):
  the first fragment of a region given inside or outside by sampling or by the box tests gives
  that class to the rest unsampled, since the other solid's boundary could part them only by
  crossing the piece, which splits it there, or running along it, which makes it shared. A
  fragment judged coincident or only by lying along gives nothing, and settling across seams
  still follows. A thread's land on the face, its groove's root and its flank sides are each
  one region across the seam and helices joining their turns, so cutting an M4x20 shaft judges 3
  fragments rather than 193 and an M8 bore 2 rather than 79
  (`a_thread_judges_a_fragment_per_region_rather_than_per_turn`,
  `threads_cut_like_the_full_pipeline` against `Input::with_carrying(.., false)`); with every
  flooded fragment also judged, no fragment of the kernel suite changed between kept and dropped.
  Of coincident faces only the first solid's fragment can stay: same orientation for union and
  intersection, opposite for difference. A difference
  reverses the second solid's kept fragments. Every result edge must then have one use each way,
  else `Open`, or `NonManifold` when solids meet only along an edge. First, an edge two operands'
  edges were joined into whose four uses are, for each operand, one face either side of that face's
  own seam (`part_seams`) goes back to one edge per operand, the moved coedges refitted on the
  operand's own piece: the surface runs on unbroken across a seam, so its two sheets only run within
  the resolution of each other there. A torus turned 1e-4 radians about Y against its copy has both
  meridian seams within 1.6e-7 of each other from the equator section to the first's equator seam,
  and joined, the difference used that edge four times.
- `Intersection`, `Split`, `Ambiguous`, `Open` and `NonManifold` carry a boxed `BooleanSite`: the
  input faces of each operand involved and a model point. The innermost step that knows a point
  sets it and outer steps only fill what is empty (`or_faces`, `or_point`).
- Before healing, a kept shell (faces joined through the pieces they share) whose pieces all lie
  within a box `SPECK` (four resolutions) across is dropped whole (`without_specks`), unless one of
  its faces lies on a surface closed both ways (a sphere, a torus), where a face bounded only by tiny
  loops could be all of the surface but a speck. It bounds nothing the kernel can hold, and dropped
  whole it leaves every other edge with its two uses. A hollow cuboid's void corner 8.2e-7 inside a
  face of a turned copy (survey seed 3717) has the face crossing the void's three edges there
  1.2e-6 to 1.7e-6 from the corner, and the corner lies within the resolution of two of the
  sections across the void's faces, so those split at it, their pieces from the crossings joined
  the void's own edge pieces, and the tip left in the union was two faces enclosing no volume
  (`Invalid`). If nothing else is kept, the result is `Empty`.
- Healing: adjacent faces on the same surface with the same orientation are merged by retracing
  without the edges between them (left apart when that fails, as for a ring around a periodic
  surface), their refitted pcurves untangled and sharpened as a split face's are, since a sliver
  loop left in the merged face (the crescent a plug 5e-6 to 3e-5 off its bore's axis leaves in the
  joined top and bottom) fitted at the default tolerance runs the wrong way; two edges meeting
  between the same faces, not at a pole, are joined when pieces of one curve, the joined pcurve
  sampled no coarser than the finer of the two it replaces: a frustum's rim vertex inside the
  crescent a sphere's equator leaves 5e-5 beside the rim, refitted at the default tolerance, had
  its chords sag across the crescent and turn the loop over. Names: `kernel-naming.md`.

## Split faces (`boolean/split_faces.rs`)

- `split_faces(solid, faces, tool, feature)` divides the chosen faces where the tool's surface
  crosses them and leaves the shape alone: valid or a `FaceSplitError` (`NoFaces`, `Undivided`
  when no chosen face comes out in more than one piece, `Boolean`, `Cancelled`). It is the boolean
  pipeline restricted (`Input::imprinting`): only chosen faces of the first operand are
  intersected (`Input::imprints_on`), only edges bounding a chosen face split
  (`Input::splits_edge`), only the first operand traced (`Input::traces`), every fragment of it
  kept, the tool's dropped, no healing (it would rejoin the pieces), only `check_closed` before
  assembly.
- Each piece is classified against the tool like a boolean fragment and named
  `FaceName::split(feature, original, SplitPiece)`: `Inside` (or on the tool) or `Outside`,
  keeping the original's `FaceOrigin`. Every edge used by a chosen face is renamed from its faces
  (`between`, or `seam` for a face using it twice; `assemble` takes the per-piece names), the
  `Plan` disambiguating repeats, so a later feature holds a piece by name.
- The document builds the tool: a plane's half-space block, an open sketch chain's swept half
  space, closed outlines swept through the body (`split::Sweep`, square to the sketch or along a
  direction through `extrude_along`) or wrapped round a cylinder or cone (`wrap_regions`, an open
  chain `wrap_chain`), or another body as it stands; a sketch mixing a chain with outlines calls
  `split_faces` twice (`document.md`).

## Interference (`boolean/interference.rs`)

- `interference(first, second)` is `Apart`, `Touching(point)` or `Overlapping(solid)` (the boolean
  intersection), or the boolean's error. Boxes farther apart than ten times the resolution are
  apart without a boolean; an empty intersection is touching when some pair of faces with near
  boxes comes within that distance.
- The touch point comes from the touching face pair whose shared box is largest, ties going to the
  one whose point (the shared box's centre projected onto the first face, confirmed on the second)
  lies nearest that centre, so flush faces report the middle of the contact.

# Blends (`blend/`)

- `blend(solid, edges, BlendShape, feature)` rounds (`Fillet`) or bevels edges by sweeping a tool
  per edge: valid or a `BlendError` naming the edge. A bevel is `Chamfer` (one distance on both
  faces), `TwoDistanceChamfer` (`first` on the measured face, `second` on the other) or
  `AngledChamfer` (`distance` on the measured face, the cut turned `angle` radians from that face,
  met with the other face's section line or circle; `AngleMisses` when it never meets, an angle
  outside (0, pi) `InvalidAngle`). The measured face of each edge is the one more of the pass's
  edges share, ties going to the smaller `FaceName`; `flipped` swaps it for every edge. Concave and
  convex edges are separate passes. A failing tool's `Profile`, `Sweep` or `Boolean` carries its
  edge, except when the failing step is the pairwise union of tools or a corner's.
- `measured_face(solid, edges, edge, flipped)` names the face a two-distance or angled chamfer
  measures its first distance on for one of the chosen edges, by the same rule as above (the face
  more of the chain-grown edges share, ties to the smaller `FaceName`, `flipped` swapping it), so
  the interface stands the first distance's arrow on the face the kernel will use.
- Selection helpers: `tangent_chain(solid, edges)` follows tangent-continuous edges sharing a face
  through their end vertices, smooth or sharp (shares `follow` with `blend_chain`, which admits
  only sharp edges). `hole_faces(solid, faces)` (`hole_faces.rs` at the kernel root) spreads from
  each selected concave cylinder, cone or torus (outward normal pointing at its axis) to concave
  faces of the same axis and to flat faces square to the axis bounded only by circles about it whose
  every neighbour is such a wall (a counterbore's floor), so a hole is taken whole while the plate
  and tube ends are not; a boss is no hole. `tangent_faces(solid, faces)` spreads across every edge
  where the two faces' normals agree within `TANGENT_FACE_ANGLE` (0.01 rad, looser than blending's
  test so fitted imported blends count) at a quarter, half and three quarters along it.
  `edge_convexity(solid, edge)` says `Convex`, `Concave` or `Smooth` for an edge between two faces,
  at the middle of the edge: smooth when the outward normals agree within `TANGENT_FACE_ANGLE`,
  else convex when (first normal x second normal) . tangent, the tangent taken along the first
  face's coedge, is positive and concave when negative; an edge with one face, a repeated face or
  other than two faces, a normal that cannot be found, or faces meeting back to back (outward
  normals opposite within `TANGENT_FACE_ANGLE`, `meets_back_to_back`: where two bores touch, whose
  sign was rounding noise) has none. The document's convex and concave edge rules use it
  (`document.md`).
- A fillet sized by chord length is resolved to a radius before the blend (`chord.rs`,
  `chord_fillet_radius`): over the chosen edges and their tangent chain it samples the angle between
  the faces' outward normals at nine places along each edge, `chord / (2 sin(turn / 2))` being the
  radius (chord of the arc between the tangent lines). An edge whose angle moves by more than
  `SAME_TURN` along it is `ChordError::VaryingTurn`, two edges at different angles
  `DifferingTurns` (there is no variable radius), an edge whose faces are all smooth is skipped
  (every one: `Smooth`), back to back faces `BackToBack`. The blend itself only ever sees
  `BlendShape::Fillet { radius }`.
- Chosen edges grow along tangent-continuous chains (`blend_chain`); smooth edges are dropped, and
  only when every chosen edge is smooth is it `Smooth`. Tools are united pairwise in rounds (a pair
  that cannot be united stays apart; a pair whose boxes lie more than `APART_TOOLS` apart is joined
  as separate lumps by `Solid::beside`) and each group is applied in one boolean, or tool by tool
  when that fails.
- Swept exactly: straight edges whose faces run along them (planes, parallel cylinders), by
  extrusion; circles whose faces share their axis, by revolution. A revolved profile may reach the
  axis (the touching point becoming a pole) when neither end extends; crossing the axis, or reaching
  it with an end that extends, is `TooLarge`.
- Every other sharp edge between two faces of any surface kind (ellipses, splines, intersection
  curves) is blended by a lofted tool (`general.rs`), as is the whole tangent chain holding one
  (`chain.rs` orders a chain into runs, a closed edge alone split in two), so joints never pair a
  swept tool with a lofted one. When the swept tools of a choice fail in profile, sweep or boolean,
  the same edges are blended again lofted before the error is reported (`planned_and_applied`).
  `Unsupported` is left for an edge not between two faces and a chain turning from convex to
  concave.
- A lofted run is solved in sections (`station.rs`): at each station, in a plane through the edge
  point square to the tangent (the cross product of the faces' normals, smooth where a marched
  edge's own tangent is not), Newton on the true surfaces finds the rolling ball's centre and
  contacts (fillet), or the feet at the chord distances or angle (chamfers), started from the
  section of the faces' tangent planes. Contact faces searched are the run's own and those reached
  across smooth edges (`tangent_faces`), the nearest solution with both feet inside its faces
  winning. A run is split where a contact moves onto the next face, at the parameter where it
  crosses the shared edge (bisection on its signed distance), so every piece is smooth on one face
  per side. When the section on the earlier faces cannot be solved at the far end of the sampled
  bracket (past a tapered rim's corner the ball no longer meets the corner's cylinder), that end is
  pulled halfway towards where the chosen faces changed until it solves on the far side of the edge;
  only a section unsolvable throughout, or while bisecting, leaves the switch where the faces
  changed. That place alone is where the new foot comes within the resolution of its face, and
  inside a corner barely wider than the ball (a box widening upwards, 2.2 mm corners under a 2 mm
  rim fillet) the old foot then lies R/(R − r) times as far past the edge, so the two sections at
  the joint stood more than `JOINT_GAP` apart (`Intricate`), or the retraced edges along the switch
  missed their ends (`Rounding(Untraced)`). A chamfer's split is moved `BREAK_OFFSET` past that
  edge, as a tool joint on a body edge leaves the boolean nothing to divide; a fillet's is not, its
  contact moving by the radius over the face's radius times the offset. Sections double from
  `FIRST_STATIONS` until the interpolated rows hold the sections between them within `OUTLINE_FIT`
  (chamfer) or `FOOT_FIT` and `ARC_FIT` (fillet), at most `MAX_STATIONS` (`Intricate` beyond).
  Station tangents of a piece blend linearly into the joint tangents, and the two sections at a
  joint, solved on slightly different faces, are averaged when within `JOINT_GAP` (else
  `Intricate`), so neighbouring pieces share it exactly. Either refusal is `TooLarge` instead when a
  section's foot or ball centre reaches past `1 - FOLDING_SPEED` of the way to the edge's centre of
  curvature (`folds`), since the blend then folds back on itself (a rim fillet over rounded corners
  no larger than it).
- A fillet chain whose sections square to the edge fold (its reach is cut below `OVERHANG`, or it is
  refused `TooLarge` or `Intricate`) is solved again with every section through the ball
  (`SectionPlane::ThroughBall`): Newton holds the edge point in the plane of the ball's contact
  circle, `(centre - point) . (n1 x n2) = 0`, so each section is the rolling ball's own and the
  sections fan about the ball centre's path (the spine) instead of the edge's curvature axis. A
  section's `bend` is then the spine's curvature `k` (from the faces' offset normal curvatures along
  `n1 x n2`, `spine_curvature`) over `1 + (centre - point) . k`, the speed of the edge point in that
  fan, and a section whose edge point lies past the spine's axis is `TooLarge`. The plan whose chord
  overhangs more wins, the square one on a tie or when the other fails; chamfers and the seam's
  sections stay square. On a box widening upwards the corner's axis moves in by the drop times the
  lean below the top, so the ball centre stands almost over the rim's centre of curvature and square
  sections fold for corners up to about the fillet plus that shift (refusing 2.4 mm corners under a
  2 mm fillet at -4 degrees), while the spine keeps the corner radius less the fillet, so the rim
  rounds down to corners `LEAST_OVERHANG` from the fillet's radius
  (`the_top_rim_of_a_box_widening_upwards_is_rounded_over_corners_down_to_the_fillet_radius`).
  Corners as large as the fillet pin the ball centre at a point where the spine turns a corner with
  no axis to fan about, and stay `TooLarge`
  (`a_rim_fillet_as_large_as_the_corners_of_a_box_widening_upwards_is_too_large`); an upright box's
  circular rim takes that size swept, its profile reaching the axis, and corners a hair larger
  make a torus whose tube nearly meets its axis, which the boolean's face windows keep clear of
  (Booleans, above).
- The tool (`loft.rs`) is a prism of ruled B-spline faces through each section's outline: the chord
  between the feet overhanging both by `OVERHANG` of its length (crossing the faces transversally),
  an apex `APEX_REACH` out along the feet's normal bisector (into the body for a concave edge), and
  planar caps at an open chain's ends. Each section carries the curvature of its fan (`Cross::bend`,
  the edge's for square sections); an outline point moves along the chain at `1 - offset * bend`
  times the edge's speed, turning back past the fan's axis, so both reaches are cut for the whole
  chain at once (`Reach::unfolded`) until every chord end and apex keeps `KEPT_SPEED` of its
  origin's speed; an overhang leaving the shortest chord less than `LEAST_OVERHANG` (100 times the
  resolution) past its feet, or an apex cut below `LEAST_APEX`, is `TooLarge`. Square, slanted and
  round ends take the swept tool's `End`s, except that a square end is extended and, where that
  would change something, clipped rather than flush (`SquareEnd::Past`): stations run on past the
  end along the faces' own intersection (`on_both`), so the clip cuts where the loft is smooth. A
  lofted chain ending at a rounded corner (a `Setback`) is `UnsupportedEnd`; a section with no ball
  or feet, or a foot outside its faces before an end plane, is `TooLarge`; `feet.rs` does not check
  lofted feet against other blends' feet.
- A chamfer is the tool's boolean. A fillet's boolean leaves chord faces, which `rounding.rs` turns
  into the fillet: each face named after a lofted run is matched to its chord surface and given the
  rolling-ball surface lofted through the same sections (rational B-spline, cubic along the run,
  the exact circular arc across it), its sense voted by the normals at its edges' middles; edges
  along the feet take the feet's rows, joints the section's arc, and every other edge (against an
  end face or another lofted fillet) is traced again between its vertices on the new surfaces
  (`IntersectionCurve::through`). The solid is rebuilt through `SolidBuilder` with every pcurve on
  a changed face or edge refitted (the feet's rows and the joints' arcs are sides of the fillet
  surface, so their pcurves there are exact straight lines, `kernel.md`), every coedge whose edge,
  ends and face are unchanged settled, and validated.
- A fillet's tool is lofted through every 2^k-th section only, the coarsest stride keeping at
  least `FIRST_STATIONS` spans whose rows hold every section within `CHORD_FIT`
  (`chord_segment`), since rounding replaces the chord and the boolean's marching cost follows its
  spans (the rim of a rounded pocket: 17 of 129 sections). A foot edge is matched to the row of a
  named face nearest its middle within `ALONG_ROW`. Rounding first moves each vertex of a foot
  edge more than `ON_ROW` off its row onto it (`onto_rows`): to where the row crosses the vertex's
  one untouched edge (the body edge into an end face, a seam), solved across that edge in the
  face's tangent plane, whose interval follows; with no untouched edge, to where it crosses
  another fillet's row on the same face. Joints are kept sections, so their vertices never move.
- `TooLarge` covers a blend that does not fit on both faces at sampled points along the edge (a
  sample on the face's boundary fits), whose foot crosses an edge of its face (other than seams and
  edges at the blended edge's ends; a foot meeting an edge counts only where the foot, a thousandth
  of its length either side of the meeting, leaves the face, so a foot lying along an edge or
  touching a corner of it does not cross: feet meeting exactly across a face use it up, a skirt's
  fill meeting a rim chamfer, two top edges of a block chamfered or filleted half its width each
  into a ridge or a half round), whose foot crosses another blend's on that face (`feet.rs`; edges
  sharing a vertex or in one smooth chain excepted, the chain's edges between them, too small an arc
  say, refusing on their own and naming the edge at fault). The feet are checked twice, at 63
  samples, over the edges' own runs before the corners and seams are found, then over the runs their
  ends reach (each end as `end_at` finds it: a free end's extension and a corner's setback count, a
  clipped, trimmed or seam end and one it refuses stay at the vertex, since a plane, round or seam
  cuts the rest away), so feet crossing only past an edge's end, still on the face (the uprights of
  a boss tapered so steeply that their fillets meet near its narrow top, where they extend up to the
  slanted top), are refused too; a foot sample counts only inside the face, not on its boundary or
  in the air an extension sweeps through. An arc edge's run goes on round its circle by the angle
  its tool turns past each end (`turned_extent`: the end's length over the innermost radius of the
  swept profile, `swept_profile`, which the tool and the check share), so a rim rounded on into a
  face it shares with a straight edge's fillet is refused where the two would meet in a crease (a
  tab narrowing to an arc, `feet_crossing_past_the_end_of_an_arc_edge_are_refused`). An edge whose
  faces meet back to back (opposite normals, where two bores touch) is `BackToBack`, since no size
  fits there. A sample past the plane of a flat face at one of the edge's ends (`end_planes`) fits
  whatever face it lands on, since that end extends or clips the tool there.
- Convex tools are lifted clear of the faces they cut and subtracted; concave ones are flush and
  added. All concave edges go first, then the convex ones are re-found by reference in the filled
  solid (errors about unchosen edges of the filled solid are `AfterFill` without an id). One not
  found because the fill used up one of its faces (a pocket's corner bevels meeting exactly across
  its walls) is carried onto the convex edges between its other face and the fills of concave
  edges on the used-up face (`carried_onto_bevels`), each fill found by its name or, when healing
  merged it into a neighbour on the same surface (the four corner rounds of a bore), by the fill
  faces whose surface holds its feet; with no such edge it is `Lost`. One re-found beside such
  fills (a pocket a little wider than twice the size keeps a sliver of each wall) is continued onto
  the convex edges meeting it at an end between either of its faces and the fills of concave edges
  on its other face, each running on at its far end into another convex edge of that face
  (`continued_onto_bevels`), so the rim runs on round the corner bevels and the result follows the
  width; only the corners differ from walls used up exactly, the bevels there meeting mitred
  instead of across the sliver's facet
  (`a_pocket_a_sliver_wider_than_two_chamfers_bevels_its_rim_round_the_corner_bevels`). A straight
  carried or continued edge whose far end meets no other edge of the blend stops in the plane of
  the wall its fill was cut against there, whether a sliver of that wall is left or the next fill
  used it up (`WallEnds`, `wall_end.rs`), extended past the end only as far as its own two faces
  reach beyond that plane, so its lifted clearance never notches the next fill; one rim edge of a
  pocket with chamfered corners thus keeps its volume as the walls are used up
  (`one_rim_edge_of_a_pocket_with_chamfered_corners_follows_the_width_onto_the_next_walls`). A boss's
  upright chosen with one base edge is not continued down the end of the base fill, which runs
  into the other side's concave base edge
  (`a_convex_edge_rising_from_one_bevelled_concave_edge_keeps_the_bevel_s_end_sharp`). When that
  fails after the fill (a convex edge `UnsupportedEnd` or `Lost`, or any `AfterFill`) the convex
  edges go first instead (`convex_first`) and the concave ones are re-found in the cut solid, joined
  by every concave edge of a face this blend made whose both ends lie on re-found edges
  (`carried_round`), so a boss's upright chosen with its base edges has its bevel first and the
  base bevel carried round it (a fillet's base arc is tangent and joins by its chain, so one base
  edge and the upright round onto the next side too); if that fails as well the first order's
  error is reported.
- Ends continuing into another chosen edge stop flush, ends on a perpendicular face stop there, ends
  on a slanted face extend past it when the extension changes nothing, else are clipped by its
  plane. An end at a corner of two or more flat faces (where earlier chamfers met) extends past all
  of them when the tool leaves through each and every edge at the corner is of the edge's kind
  (`out_through_corner`), so the edge's tool reaches the corner as its chamfer's half-space would
  (three convex chamfers on flat faces then also take a triangle corner, below). Where the
  extension would change something and the end face belongs to another chosen straight edge of the
  same kind sharing one flat face (concave edges round a boss's outside corner, convex edges into
  an inside corner), both ends are mitred (`mitre`): each tool extends past the vertex and is
  clipped by the plane through it bisecting the two edges.
- An end where several other faces meet and neither `out_through_corner` nor `out_through_blends`
  (below) applies takes the one flat face among them that borders one of the edge's faces there and whose
  plane holds both faces' other edges at the vertex (`spanning_end_face`), and ends on it as on a
  lone end face: a pocket's floor edge running into the front face where the outer corner's bevel
  lands exactly on the pocket wall, the bevel touching the vertex along the wall's end line only
  (`a_floor_edge_ending_where_a_corner_bevel_meets_its_wall_is_clipped_by_the_front_face`).
- An end at a corner earlier blends made (`out_through_blends`: the uprights of a box whose top
  edges were filleted before, a pocket's corners over its rounded floor) extends out through them
  when every sharp edge there is of the edge's kind, at least one end face rises smoothly from one
  of the edge's own faces (an earlier fillet) and the others are flat faces the tool leaves through:
  past the farthest of `BOUNDARY_SAMPLES` points along each rising face's edges by `END_MARGIN` of
  the reach, and only when that point lies outside the body for a convex edge, inside it for a
  concave one (so an inner edge under rounded top edges is not stretched up into the air). Each
  rising face must also curve the edge's way (`curves_alike`): every sample of its edges on the
  material side of its tangent plane at the vertex for a convex edge (a fillet), on the air side for
  a concave one (a fill). A boss's upright rising from the fills of its foot is therefore never
  extended down through them: the tool would cut the plate under them, and on an overhanging boss
  the extension, measured along the fills' long edges, reached past the plate's underside, so the
  one point outside let a chamfer cut through the plate. The tool then trims the earlier fillets
  where it crosses them, its face meeting theirs along their intersection curve: a chamfer of any
  size, and a fillet no rolling ball fits on along the seam between them (`seam.rs`, below). The
  extension only measures the rising faces' edges, so it trusts a face to reach no farther inside
  than along its boundary. With only one top edge filleted the upright's chain grows on over that
  fillet's end arc instead, so a size above the arc's radius is `TooLarge` naming the arc.
- An end clipped by a curved face (a notch's floor edge running out through a round wall) is
  `End::Trimmed` when that face is a cylinder, cone, sphere or torus (`round_end.rs`, `Round`): near
  the end (`Cut`: from the vertex, `behind` back along the edge, `span` across) the tool loses what
  lies beyond the face's surface, a revolved profile's region (for a torus seen from outside, the
  quadrant corner the face faces, so the tube's other quarters keep their material). The quadrant is
  read from the torus face's own normal at the middle of its uv box (`facing`), never from the
  cut's direction; a face facing no one quadrant (leaning less than `LEANING`) is cut by the whole
  tube's outside. A concave tool also loses what lies beyond each round face beside the end
  (`beside_ends`), anchored at the corner those three share, and its feet may cross the edges to
  those faces without `TooLarge`; an end beside a face neither flat nor round keeps none. The
  regions of one end are united first and the tool cut once by each piece of the union
  (`united_cutters`; a pair that cannot be united stays apart): a rim fillet's torus beside a
  notch end trimmed by the round wall under it meets the wall tangentially, and cut one after the
  other, the trimmed tool's face on the wall lay tangent to the torus region, which met the tool's
  edge on that face anywhere within some 2e-3 of the tangent circle and left the fillet's face
  untraceable (`Split`).
- Refused corners, each pinned by a test: the upright of a boss whose foot an earlier blend rounded
  is `UnsupportedEnd` when chamfered with unequal distances on its faces (no ball has those feet,
  so nothing runs down the seam), or past the run-down range (below). A circular edge whose
  extended sweep
  would pass a full turn is `WrapsAround`. `survey.rs` (ignored, in the stress job) chamfers and
  fillets every corner of twenty bodies, and every one blends.
- Three straight edges of one kind filleted at a vertex of three planes get a spherical corner
  (`corner.rs`: a hexahedron minus the rolling ball, subtracted at a convex corner and added at a
  concave one, a pocket's inside corner at its floor); other corners mitre. The corner is built
  in the planes' normals turned to face away from the tool (`away_from_tool`): outward for a
  convex corner, whose tool lies in the material, inward for a concave one, whose tool lies in
  the air, so one construction serves both.
- A straight edge whose ball corners' setbacks at its two ends meet within the resolution is used up
  by the corners and has no tool of its own (`Span::UsedUpByCorners`); setbacks passing each other
  are `TooLarge`. A 4 mm pocket's corners and floor edges filleted 2 mm so fill it to a bore over a
  hemisphere, the four ball corners sharing one sphere, and with its rim edges too the rim is
  carried onto the bore's circle (`carried_onto_bevels`) and rounded into a torus meeting the
  hemisphere tangentially, the walls used up
  (`fills_using_up_a_pocket_s_walls_carry_its_rim_onto_the_corner_bevels`). The corner rounds touch
  each other along the walls' middles, so united in pairs they are `NonManifold` and stay apart, and
  each is added to the body alone.
- A straight edge filleted, alone at its vertex, with the radius of the two earlier cylinder
  fillets that rise from its faces there and rest on one flat face (`after_blends`: the uprights
  of a box whose top edges were filleted at the same radius, convex, or the corners of a pocket
  whose floor edges were, concave) gets the same spherical corner: the three planes are its faces
  and that flat face, the virtual edges along the earlier fillets only give the setback planes'
  directions, and it applies only when the ball's centre lies on both cylinders' axes and level
  with the vertex (`ON_AXIS`), so the edge's tool ends flush there. The body equals filleting all
  the edges at once.
- Any other fillet of such an edge rolls its ball on along the seam between the earlier blends
  (`seam.rs`): a straight, exactly swept edge alone among the chosen edges at a vertex no corner
  takes, continued there tangentially by an unchosen sharp edge of its own kind (the seam) whose two
  faces rise smoothly one from each of its faces, whose other edges there are straight and smooth,
  one on each of its faces, and whose faces meet smoothly at its far end (the tip): a box's
  uprights under smaller top fillets, a pocket's corners over its rounded floor, a boss's uprights
  down the ridge between the fills of its foot, upright or leaning (a tapered box, pocket or boss).
  The ball leaves the edge in the section whose feet reach those other edges (the earlier fillets'
  tangent lines), found along each foot line (`onto_the_seam`) and required to be one section, the
  same distance along the edge for both feet within the resolution: at the vertex for an upright
  under square fillets, past it or short of it for a leaning one. The edge's tool ends there:
  `End::Flush` at the vertex, else `End::OntoSeam` extending or shortening it, its cap square to the
  edge with its corner where that plane crosses the seam (extended) or on the edge (shortened). A
  concave tool reaching onto the seam is sunk `CLEARANCE` of its reach into the material rather
  than lying on the walls, which past the vertex meet the earlier fills tangentially
  (`sunk_profile`); each sunk line is classified at `SUNK_STATIONS` points and where it crosses a
  clipping end's plane, and a point outside the body and short of every clip refuses the end
  (`UnsupportedEnd`), so a wall thinner than the sinking (a pocket widening 26 degrees up a block
  leaving it 0.25 thick at the rim) is refused rather than poked through. Sections are solved on the
  seam's faces in planes square to the chord between the first ball centre (the edge's own section
  there, solved square to the edge) and the last (the tip less the radius along the faces' common
  normal there), each by Newton from the one before (`station::rolled_ball`); planes square to the
  seam itself turn the ball back below the earlier fillets near the vertex once the radius passes
  half theirs. A section counts only with both feet in their faces and its centre a full radius
  from both surfaces, which refuses the larger ball poking through a convex face (a radius above the
  earlier fillets' keeps the crease); concave faces never limit it, so a boss's upright rolls down
  its foot at any size its section reaches the seam within. The tip's section is set, not solved:
  both feet at the tip, the arc a point of weight 1. Sections double from `FIRST_STATIONS` until the
  rows hold the middles within `FOOT_FIT` and `ARC_FIT`; the chord leans ever further from the
  edge's own direction as the edge leans outwards, and past about 26 degrees (a box widening
  upwards, a boss overhanging by 30) the sections near the vertex graze its planes and never
  settle, so the crease is kept. The rolled face is the rational rolling-ball surface through them
  with the run along v, so its row at the tip is a pole (a column cannot be one, `kernel.md`), named
  `FaceName::blend` of the feature and the seam's edge. After the booleans and rounding, the cap
  (the face of the arc joining the first row's two feet, with one loop, at the cap's corner) is
  found by position and the solid rebuilt with the rolled face in its place: the cap's other edges,
  and on each of the seam's faces the run of edges from its foot to the tip passing along the seam,
  are dropped, with every vertex only they reach other than the feet and the tip and every edge at
  such a vertex (`closed_over`, refused when that takes the arc, misses the cap's corner or reaches
  past the cap), each run is replaced by its foot (exact sides of the rolled face; new names
  `between` their faces, `between_at` when that name is taken), and a face left with no loop (the
  sliver of a side above a shortened tool) goes. When anything fails once a seam was found, the
  plan is applied again with creased ends (`Seams::Creased`). The bodies match the ball's opening
  of the earlier body (the box and pocket tests integrate it, upright and leaning).
- A chamfer runs down the seam the same way (`Across::Chord`), but only at an end that has no other
  (`end_at` with no seams refuses it: a boss's upright over the fills of its foot); under a box's
  top fillets its tool still extends out through them. Its equal setback `s` on two flat faces
  (`Ball::of`; unequal ones, or a face that is not flat, take no seam) gives the ball whose
  contacts are its feet, radius `s tan(a / 2)` for the faces' inner angle `a`, which rolls down the
  seam as above; the run-down face is the ruled surface between the two foot rows (degree 1
  across, no weights, the tip's row a pole), named as the rolled fillet with
  `FaceOrigin::Chamfer`, its rows checked against the feet only. For an upright boss the chords
  are level and the face leaves the flat smoothly; the volume removed below the flat is
  `s^2 R / 3` per corner under fills of radius `R`, which
  `an_upright_of_a_boss_chamfered_runs_its_chamfer_down_between_the_foot_fills` integrates. A
  leaning upright's run-down folds off the flat where it starts, since the ball's feet leave the
  flat's foot lines along the fills' curvature rather than along the edge: 2 degrees at a 4 degree
  lean and 1.5 mm, 19 at 30 degrees and 3 mm. The leaning range is the rolled fillet's: an
  overhang of 24 degrees at 3 mm or 30 at any size finds no seam and stays `UnsupportedEnd`.
- Three convex straight (`Sweep::Along`) edges chamfered at a vertex of three planes end on a flat
  triangle (`chamfer_corner.rs`), as other CAD tools make it, rather than the three half-spaces
  meeting in a point: on each face the two chamfers' foot lines meet at a point, and the corner
  plane passes through those three. The corner's tool is a tetrahedron of the three face planes
  lifted by `CLEARANCE` times the reach and that plane, subtracted with the edges' tools; its face
  is `FaceName::corner(feature, VertexName::of_faces(..))` with `FaceOrigin::Chamfer`. Each strip
  then ends on one side of the triangle (a box with every edge chamfered has 6 + 12 + 8 faces). The
  corner is left to the half-spaces when the vertex or the three chamfers' tip does not lie beyond
  the plane, or the plane does not cross each edge within its length.

# Patterns (`pattern/`)

- `pattern(solid, copies, feature)` places a copy for each `PatternCopy` (an index `[column, row]`
  and a `Similarity`, so copies may be mirrored or scaled through `Solid::mapped`) and unions the
  original with every copy: valid or a `PatternError`. `pattern_copies` unions the copies alone,
  leaving the original out, for the document to cut or join a repeated feature's tool; one copy at
  `Similarity::IDENTITY` only names it, which the document uses for a tool it built where the copy
  lands.
- Copies are unioned in pairs, round by round (about log n rounds of booleans on neighbours, not n
  booleans against an ever larger body); copies that do not touch stay separate lumps of one body,
  and coincident faces of touching copies merge by healing. Copies meeting only along an edge or at
  a point (a union that is `NonManifold`) are kept as separate shells (`Solid::beside`, which
  appends the arenas with shifted ids, accepted when it validates). Any other union failure is
  `PatternError::Union` naming the copies of both sides, the original as `[0, 0]`.
- Copies are renamed and given `FaceOrigin::Copy` (`kernel-naming.md`); the original keeps every
  name and origin.
- `blend_copy(solid, edges, shape, copy, feature)` blends edges of one copy for a repeated fillet
  or chamfer: `blend` under the pattern's id (so the faces it makes are the only ones of that
  origin without a copy), then each such face's origin becomes a `Copy` of `copy` with the blend's
  `feature`. Its names stay the blend's own (`FaceName::blend(pattern, edge)` of the copy's edge).
- `shell_copies(solid, open, walls, pattern, feature)` hollows a body holding a pattern's copies
  for a repeated shell: `shell_walls` under the shell's `feature`, then each inner face named
  `FaceName::shell(feature, n)` of a face `n` whose origin is a copy of `pattern` becomes a `Copy`
  of that copy with origin `Shell` of the feature (`Solid::with_face_origins_named`, names kept).

# Closing faces (`enclose/`)

- `enclose_faces(solid, faces, feature)` turns chosen faces into a closed tool: valid or an
  `EnclosureError`. Their open edges (used by a chosen face and an unchosen one) are chained into
  loops; a vertex where two open edges start is `OpenBoundary`. Each loop takes the first support
  holding it within `LINEAR_RESOLUTION`: the plane of an unchosen flat face beside it, the surface
  of an unchosen curved face beside it (the face a pocket was cut into or a boss stands on), else a
  plane fitted to its edges; none is `NotFlat`. A curved support must be a cylinder, cone, sphere or
  torus (`NotElementary` otherwise), and a loop not closing in its uv (around the cylinder or a
  pole) is `AroundSurface`.
- Loops on one support (one plane, or one surface by `same_surface` with the same face sense) are
  nested by containment, in the plane's frame or the surface's uv (samples projected in a chain,
  then shifted by whole periods next to the first loop), into cap faces: even depth an outer loop,
  odd a hole that must wind against it (`Openings` otherwise). A flat cap's normal follows its
  outer loop's winding. A curved cap is a patch of the neighbour's surface with its sense reversed;
  an outer loop winding the other way in uv is `Openings`.
- Chosen faces are copied with surfaces, names, origins and settled pcurves; caps are added with
  pcurves fitted in their surface's uv (`SolidBuilder::add_loop`, which places a loop across a seam
  in one piece), named `FaceName::closure(feature, edge names)` with the origin of the unchosen
  face beside them. A shell meshing inside out (`SolidBuilder::inside_out`) bounds a cavity: every
  face and loop is turned over and the result is `Bounds::Cavity`; otherwise `Bounds::Material`.
  Validation catches the rest (a lone flat face closing on itself) as `Build`.

# Shell (`shell/`)

- `shell_walls(solid, open, &Walls, feature)` offsets every face by its thickness and subtracts the
  result; `shell(solid, open, thickness, feature)` is `Walls::inside(thickness)`. `Walls` holds the
  thickness, a `ShellSide` and `faces`, a thickness of their own per face (`Walls::of`; refused on
  an opened face as `OpenedFaceThickness`, below the resolution as `InvalidFaceThickness`). Offsets
  are exact planes, cylinders, spheres, tori and cones (a cone offset past its apex is framed again
  on the same nappe); splines, extrusions and revolutions are `UnsupportedFace`.
- `ShellSide` splits each face's thickness between inside and outside (`inward_share`: `Inside` 1,
  `Outside` 0, `BothSides` half). The outward part first grows the body (`grown`, `Offsets::grown`:
  every closed face moved out by it, opened faces left where they are so the walls end flush with
  them, `Naming::Kept` so the outer faces keep their names, a concave round tighter than it dropping
  like any collapse); `find_crossing` on the grown body refuses walls running into each other as
  `Walls` naming the original faces (matched by name). The inward part is the inner solid as below,
  subtracted from the grown body (`Hollowing::body`); outside alone leaves every closed face at 0,
  so the cavity is the body as it was, its faces named after the shell. A void's opening prism
  starts the outward part inside the void (`Hollowing::beyond`) and reaches the opened face's
  thickness, so the lining grown into the void opens too.
- Flat faces open, and so do cylinder, cone, sphere and torus faces that can be offset outward
  (outside every void, no smooth edge to a closed face): their inner face passes through the opening.
  Any other curved opening is `CurvedOpening`, since the swept opening below needs a plane, and a
  curved opening never falls back to it (the outward attempt's error is reported).
- `inner.rs` solves each vertex on the offset surfaces of its faces; a vertex its faces leave free
  is also held to the axial plane through any round seam at it, so both ends of a seam stay on one
  ruling. `edge.rs` rebuilds a line or circle edge through its offset ends when that lies on both
  offset surfaces, else takes the branch of the offset surfaces' intersection through both ends;
  an open edge whose ends pass each other shrinks to nothing.
- The topology is kept except where the offset changes it (`collapse.rs`):
  - dropped faces: a cylinder, sphere or torus curving more tightly than the thickness; a flat
    face bounded only by circles of one cone whose offset tip passes the face's offset; a one-loop
    face whose offset edges all shrink to nothing or all but two apart from each other (a chamfer,
    a narrow top, a cone band closing into a ridge). Shrinking faces are found from the solved
    vertices, then everything is solved again without them, round after round. A four-sided face
    whose edges all shrink first tries closing into a ridge along either pair of opposite edges
    (`narrow_to_ridge`): the pair is kept when, solved again with the other pair vanishing, its two
    edges, merged into one between the faces beyond them, neither turn over nor shrink to nothing;
    only when neither pair holds do all four vertices merge into one;
  - when a settle round finds faces whose every edge reversed (a chamfer's corner triangle
    shrinking to a point) among other shrinking faces, those collapse alone first, if a layout
    with just them builds (`closing_whole_first`); otherwise the whole set collapses as before;
  - a shrinking face whose every neighbour closes in the same round or before (a vertical chamfer
    between closing sides and corner triangles) is kept when the round's whole set cannot be laid
    out and the set without it can (`keeping_enclosed`): its edges all vanish and it stays as a
    face inside the corner's cluster (below), so a 100×100×30 box chamfered 10 mm all round and
    shelled 13 mm keeps a rhombus at each vertical chamfer between the four horizontal chamfers;
  - a face with no reversed edge but some vanishing, whose offset outline flattens to nothing
    (uv area under `FLATTENED_OUTLINE` of the original's, `Layout::outline_flattens`), closes
    across its vanishing edges: a bottom chamfer shelled exactly to the line where the bottom
    meets the top chamfer;
  - when settling fails, it is tried once more from the start (`Rivals::LargerFirst`), each
    round whose shrinking faces cannot all be laid out together closing, of two that share an
    across edge, only the larger (`larger_rivals_first`), later rounds closing the other if it
    still shrinks; a retry that fails too reports the first attempt's error, so refusals keep
    their words: the sides of a 150×150×40 box chamfered 15 mm and
    shelled 14.5 mm reverse the same vertical edges as the vertical chamfers between them, but
    only the sides close, leaving the chamfers as small rhombi
  - a one-loop face whose kept edges form two sides apart is dropped by how its offset outline
    turns: the loop's offset vertices projected onto the original surface enclose a uv area of
    opposite sign or none (`Layout::outline_inverts`). With at least one side a chain (a rim split
    by another face's seam) the face drops only when the outline is found turned over; with two
    single edges it drops unless the outline is found still the right way round, so the rim
    strips beside a corner triangle survive when the top above them opens outward. Counting
    edges alone closes faces of a chamfered box that survive. Such a dropped face is a `Band`
    closing into a ridge between the faces beyond its two sides (`Rim`s, both walked from one end
    of the band to the other): each joint of one side lies
    across the rim of the other side nearest to it on the original body, which orders the joints of
    both sides along the ridge (`ridge`, refused when they do not follow each other in order), and
    is solved on the offsets of the faces beyond the rims on both sides (a vertex of two offset
    surfaces held by a seam plane when its own faces leave it free). Each stretch of ridge between
    consecutive joints becomes a new edge (a `Span`, its curve rebuilt from the open rim of the
    two) between the faces beyond the rims covering it, and each rim maps to the stretches it
    covers in order. Bands stacked side by side, every rim of one side lying beyond the next band,
    close as one band (`stacked`): its rims are the outermost sides, the next band's far side reversed
    when its rims run the other way along the ridge (compared on the edge they share), and each
    across edge's end on a shared boundary is tied into the cluster of the nearest across end of
    the band before (`boundary_ties`), so seams turned apart on a narrow chamfer and the narrow lid
    above it still meet one ridge vertex. A band whose rim's far face drops but is no band beside
    it, or whose side lies beyond several faces of which one drops, has no surface for its joints:
    `ShellError::ClosesBesideClosing`, naming both faces;
  - vanishing edges merge their vertices; a merged vertex must lie strictly inside the offset of
    each face that shrank away there, and beyond an opened face offset outward, so the cavity still
    opens through it, else the edge shrinking to nothing is reported (`Collapses::closes_over`);
    a split's points may lie on such an offset within `OFFSET_TOLERANCE` as long as one lies
    strictly inside (the face closed to a line through them);
  - an edge between two faces that both close as bands (a bottom chamfer and the side above it)
    vanishes into the ridge, and the edges beyond them, now with the same ends, join across both;
  - when a round's layout cannot be built, a face touching vanishing edges on whose offset no
    corner of any cluster it touches can be solved (`split::stranded`: a vertical chamfer left
    inside a corner whose sides closed, a bottom chamfer whose ends both lie in such corners)
    closes, and the round is tried again; the split points must still lie inside its offset. It
    closes across its vanishing edges when its other edges form two sides, a band (the bottom
    chamfer, stacked onto the closing side beside it), else across every edge whose ends lie in
    one cluster;
  - a vertex of four to `MAX_SPLIT_FACES` (64) faces whose offsets do not meet is split along a
    triangulation of its cycle of faces (`split.rs`). When its edges are all convex, all concave,
    or convex but for one concave edge, a triangle's point must lie inside (convex) or outside
    (concave) every other face's offset as `Shape` says. Any other mix is read as a formula over
    the faces' planes (`formula.rs`, `Arrangement`), faces on one plane (pieces a boolean left
    touching only at the vertex) counting as one plane: convex edges intersect and concave ones
    unite, the planes parted first into the groups the concave edges join (intersected), each
    group into the groups its convex edges join (united), alternating, each plane once. A cycle
    no such formula reads, or naming one pair of planes both ways (the inside corner of three bars
    meeting at a frame corner, one bar pitched or turned so that four planes meet there), is read
    as the union of its runs of convex edges, each run the intersection of its planes, so a plane
    may come round in several runs (`Formula::by_runs`); that reading is kept only when, over every
    choice of sides for up to `MOST_RUN_PLANES` (12) planes, it equals the intersection of its runs
    of concave edges, each the union of its planes, and when for each edge some choice of the
    other planes leaves it the intersection (convex) or union (concave) of its two planes. The
    cycle alone does not settle the formula where both kinds of edge part the planes at one level:
    three gables crossing at one point read concave edges first as the intersection of two unions,
    when the corner is the union of the three gables. So the readings (`Readings`) come in turn,
    lazily: the concave-first one, the runs, then every other grouping parting by either kind of
    edge at each level (`Formula::orderings`, at most `MOST_READINGS`, 16), each once, and the
    split keeps the first whose triangulation or chord set fits (`split::triangulated`); with none,
    the corner is `Corner`. `stranded` counts a face reached when any reading reaches it. A
    triangle's point
    is kept when, with the other planes on the side their residual puts them (either side within
    `OFFSET_TOLERANCE`), the formula turns on each of its three planes, and two triangles naming
    the same three planes (through different faces of one plane) never merge, since those faces
    meet there only across a seam. Faces of one plane may join
    across the corner, and so may the two visits of a face coming round twice: each set of
    non-crossing chords between them, fewest first
    (`split/glued.rs`), cuts the cycle into rings, the faces a chord joins glued into one slot; a
    ring of three or more slots is triangulated as before, a ring of two is a stretch of the edge
    between their planes, its point the cluster centre's foot on that line, kept by the same
    test. A set of chords is kept only when every seam's midpoint lies inside one face of its
    plane: with the other planes on their sides there (those through it either way), the formula
    is that plane alone (`Formula::alone`), otherwise the seam would glue faces of a plane that
    stay apart while the faces of the plane that join stay split (a pitched bar's frame corner
    offers both its doubled planes as chords; only the one its bars share inside the corner
    holds). Chords become seam edges, and the built inner solid merges the faces across them
    (`merge.rs`, keeping the smallest name) and joins the edge pieces the seams parted: of two
    crossing gable ridges of different slopes the higher runs on through the crossing, the lower
    stops on the higher's roof, whose two faces there become one. A chord between two visits of one
    face is a slit, an edge that face would use on both sides: the plan keeps it while the face's
    loop is gathered (each visit's detour is keyed by the face and the spoke arriving there, so
    the visits differ), then the loop is cut at its two uses into two loops, the one enclosing a
    positive area on the face's plane first (`split/slit.rs`, `parted`), and the slit is retired.
    The face gains a hole: a cross gable whose ridge meets the main ridge at its height and ends
    just past it leaves its stub touching the main ridge at one point, the back roof wrapping round
    it, and inside, where the main ridge stands higher, the stub stands clear of the ridge as an
    island on the back roof. The triangulation is searched by
    dynamic programming over the cycle (`Search`, each triangle's point and each diagonal memoised),
    taking the valid one with the fewest diagonals between coincident split points, ties to the
    earliest apex: otherwise a corner where a whole top closes could map both ends of a ridge to
    one point instead of rising to the apex. A cluster of merged vertices that
    cannot be placed at one point is split the same way (`Cluster`): the cycle walks spokes (an
    edge and the cluster vertex it leaves), so a face may come round more than once and an edge
    with both ends in the cluster gets a split point at each end; dropped faces are walked through,
    a band's two rims contracted onto one slot; split points that coincide are merged with no edge
    between them, a triangle naming one face twice is refused, and so is merging two triangles
    naming the same three faces (otherwise the four corners of a box whose top closes into an apex
    could tie, in fewest merges, with a fan of copies of one corner that never rises to the apex).
    A face kept with every edge vanishing and every vertex in the cluster (the rhombus above; at
    most one) lies inside the cycle: the triangulation is then a star (`Search::star`), triangles
    of that face and consecutive cycle faces (the slot `INNER`), each gap between them
    triangulated as before, and the face's loop the edges between its consecutive star
    triangles. Every triangle not naming it must also lie inside its offset. Every split point must lie
    strictly inside each face that shrank away there, and at least one beyond an opened face
    offset outward: a top closing between converging rim chamfers becomes a roof whose ridge or
    apex alone pokes through the opening, its corners below it. A top whose roof stays below the
    opened face cannot open and is refused;
  - a layout refused as `Corner` is built again with every straight edge at that corner (and at
    the far ends of edges already rerouted) lying on the plane of another face there, a plane
    neither of its own faces has, rerouted (`Layout::new`, `rerouted_at`): it ties its ends into
    one cluster as a vanishing edge does, so the cluster's split can give its offset another pair
    of faces. A cavity whose ridge runs along a wall's top over its inside corner grows its ridge
    in front of that wall, so the wall's top edge becomes the ridge running on past the corner
    plus a new edge between the wall and the back roof, and its far corner splits with a new edge
    between the back roof and the end wall. Rerouting is tried only after a refusal, and when it
    fails too the first `Corner` is reported.
  - a settled layout whose inner solid cannot be built is searched for pinches (`pinch.rs`): a
    corner of a flat face whose offset passes across a straight edge of the same face's outer loop,
    from one side of the edge's line to the other, its foot inside the edge both before and after
    (`pinches`); on a face with holes only the holes' corners count. That is where two crossing
    ridges or valleys of nearly equal height swap inside: the lower ridge's ends stop on the higher
    one's roof, and as their walls sink at different rates those ends pass through the other ridge.
    The body is rebuilt with each such edge cut at the mean foot of the corners crossing it and a
    seam from each corner to the cut, parting its face into pieces of one name and surface
    (`seamed`, through `Plan::build_placed` so each piece maps back to its face), the offsets
    carried over (`Offsets::onto`) and the seams made to vanish (`Collapses::closing_seams`). The
    corners and the cut then form one cluster split as the crossing of equal ridges is: inside, the
    ridge that ends up higher runs on through the crossing, the other ridge's roofs are each parted
    by it into two faces of one name, and the pieces of the planes glued across merge. A seam from a
    hole's corner joins the hole to the outer loop, which alone would be a slit the face uses on
    both sides, invalid in a solid; so the face is also parted by a bridge, a second seam from
    another corner of the hole to the nearest corner of the outer loop it reaches inside the face
    without touching an edge or another seam (`pinch/bridge.rs`, every edge of the face straight).
    The bridge never vanishes, and the built inner solid merges the two pieces across it
    (`Seamed::bridged`, `merge.rs`): a cross gable ending inside the main roof with its ridge just
    below the main ridge's height pokes its end out of the back roof, a hole of that roof, and
    inside, once its ridge stands higher, runs on through the main ridge, the hole opening through
    the ridge into a notch of the back roof and the front roof parted in two. A hole's corner
    crossing the outer loop is never built as it is: the hole would leave its face and the wall
    cross itself (the plain build may still validate), so the plain inner solid is refused there
    (`pinched_holes`) and the seamed one tried. When the rebuilt body fails too, a `Walls` refusal
    names the first pinch's faces: the crossed edge's two and those at its corner, or only the faces
    whose holes cross when no other corner does (a boss moved past the plate's edge names the
    plate's top).
- A pinch whose corners all lie on one face, none on a hole, is the cavity dividing: a wall's offset
  (the floor of a groove) passes the face beyond the crossed edge (the bottom), so the cavity splits
  into chambers. `Hollowing::inner` then builds the inner solid again with that face offset outward
  as an opened one is, and subtracts its wall back as a prism of its outline reaching from beyond
  the opening to the thickness (`opening_behind`), named after the face, round after round while new
  such faces appear. The face must be flat, closed, of no void, with every edge sharp and convex, no
  face leaning over it and no smooth edge to a closed face (`walled_off`), where its wall bounds the
  cavity across its whole outline. A block crossed by two V-grooves and shelled closed thicker than
  the floor below them keeps one cavity per chamber.
- An opened face with no smooth edge to a closed face is offset outward by the largest thickness
  (`Walls::reach`), so the inner solid passes through it and the body needs room only across its
  walls; the attempt counts only when every
  closed face's inner face, dropped ones aside, survives the subtraction. A face of a void
  (`Solid::void_shells`) is never offset outward: its opening is a prism of its own outline
  reaching the thickness into the material.
- Otherwise (or when that fails) every face is offset inward and a prism swept outward from the
  offset copy of each opened face is unioned before subtracting, which needs the thickness below
  half the body in every direction. The prism's sides are square to the opened face, so a closed
  face meeting it at a sharp edge and leaning over it (outward normal along the opened face's, a
  chamfer round the rim) would be cut thinner than the thickness: `ShellError::Overhang`, refused
  before building. An opened face the inner solid leaves where it is (walls outside) has no prism
  cutting into a wall, so it is not checked.
- `ShellError::Walls` names the faces whose offsets failed to build or settle, up to
  `NAMED_WALL_FACES`; a failure spread over more names none. A face whose offset boundary crosses
  itself is named, since validation blames the face a tessellation error names
  (`ValidationError::faces`). When the outward attempt only fails to
  keep every wall and the inward one fails with an error naming its cause
  (`ShellError::names_the_cause`), that error is reported instead of `TooThick`.

# Offset faces (`shell/offset.rs`)

- `offset_faces(solid, faces, distance)` moves each face along its outward normal (positive grows
  the body) and lets neighbours extend or trim to meet it: valid or an `OffsetError`. It is the
  shell's inner solid with one distance per face (`Offsets::moving`: chosen faces `-distance`
  inward, every other face 0), so vertex solving, edge rebuilding, collapses and corner splitting
  are the shell's. A face at distance 0 keeps its surface whatever it is (splines, extrusions and
  revolutions included) and an edge between such faces whose ends did not move keeps its curve;
  only a moved face must be a plane, cylinder, cone, sphere or torus (`UnsupportedFace`).
- Faces keep their names and origins (`Naming::Kept`), and edges keep theirs (only edges the offset
  makes new are named `between` their faces, disambiguated by the plan), so edges told apart by
  `between_at` or `occurrence` stay apart and references survive; the shell names its inner faces
  after the shell instead and renames every edge from them.
- A face that would vanish (`Collapses` drops a cylinder, sphere or torus gone to nothing, a face a
  moved neighbour closes up) is `Vanishes`, never dropped silently. After a valid build,
  `find_crossing` must find no face pair crossing (`Crosses`); a body failing validation first is
  `Invalid`. A moved face beside an unmoved face it was tangent to cannot keep that tangency, so its
  edge is `UnsupportedEdge`; moving the whole tangent chain (`tangent_faces`) keeps every tangency
  (radii grow by the distance).

# Moving faces (`shell/moving.rs`)

- `move_faces(solid, faces, motion)` carries the chosen faces by one `RigidTransform` (a shift, a
  tilt about an axis, or both) and lets neighbours extend or trim to meet them: valid or a
  `MoveError` (`Unmoved` when no point of the faces' edges travels past the resolution, sampled at
  `TRAVEL_SAMPLES` per edge, so a tilt about an axis through a face's only vertex still counts;
  `NothingToMove`, `MissingFace`, `UnsupportedFace`, `UnsupportedEdge`, `Vanishes`, `Corner`,
  `EdgeCollapses`, `Invalid`, `Crosses`, `Cancelled`). It is the shell's inner solid with
  `Offsets::carrying` and one `Motion::Rigid`: the moved faces' surfaces are their own
  transformed (`Surface::transformed`, so any surface kind moves, splines included), their residual
  is the original's at the point pulled back by the inverse (`Offsets::pulled_back`) with the
  normal carried forward, and the reach is the farthest travel. A neighbour must still be one the
  shell can extend (the edge rebuilding and `intersect_surfaces` decide).
- `move_each(solid, groups)` is the same with a motion per group of faces (`Carried`: faces and
  their `Motion`; `Offsets::carrying` keeps one per group and each face's group in `Motions`). A
  `Motion` is `Rigid` (a transform and its inverse) or `Tapered` (a draft's `Taper`: points carried
  by its shift, nought but for replace face, then by scaling their distance from its axis by the new
  radius over the old at their height, pulled back by the reverse, no turn of directions, its new
  surface given and its residual the signed distance to that surface directly). An edge between faces of two groups is tried carried by each
  group's motion in turn and otherwise rebuilt or intersected like one between a moved and a still
  face, since `Offsets::shared_motion` takes an edge's carried curve unchecked only when all its
  faces share one motion; a taper carries a coaxial circle (radius scaled at its height) and a line
  in a meridian plane, nothing else. The reach is the farthest travel of any group. Draft and
  replace face are built on it.
- Corners touching a moved face start solving from their carried point (`Offsets::carried_with`), so
  a seam vertex of a shifted bore lands on its own side of the circle, not the antipode; hints on a
  moved face are taken on the pulled-back point and seam planes of a moved round face are carried
  with it. An edge with a moved face is first tried as its curve carried by the motion
  (`edge::carried`): taken when its ends land and it lies on both faces (always when both moved), so
  a shifted bore keeps exact circles where it meets a still plane; otherwise the shell's rebuilding
  (a degenerate rebuilt circle falls through rather than failing) and then the surfaces'
  intersection, so a tilted top meets a round wall in an ellipse. Edge reversal and outline inversion
  are judged on points pulled back when every face of the edge moved.
- Faces and edges keep their names (`Naming::Kept`); a face that would vanish is `Vanishes`, faces
  crossing afterwards `Crosses`. A moved face tangent to a still one (a fillet along it) cannot keep
  the tangency unless it moves along it: shifting a top up with the fillet along its rim works,
  the top alone does not.

# Drafting faces (`shell/draft.rs`, `shell/taper.rs`)

- `draft_faces(solid, faces, neutral)` drafts each `DraftedFace` (a face and its own angle in
  radians) so that it makes that angle with the pull (the neutral plane's normal), a positive angle
  leaning the outward normal toward the pull and narrowing the body that way; a face already at its
  angle is left out. `check_draftable` (public, the document's pre-check) takes planes, and
  cylinders and cones whose axis runs along the pull; any other surface is `NotDraftable`, a round
  face about another axis `OffPull`. An angle not finite or steeper than `STEEPEST_DRAFT` (89°) is
  `TooSteep`, a plane parallel to the neutral plane `AlongNeutral`, no face `NothingToDraft`, every
  face at its angle `AlreadyDrafted`, a face listed twice taken once.
- A plane turns rigidly about the line where it meets the neutral plane: the turn is the angle less
  its present angle (`asin` of the outward normal along the pull), about `normal × pull`. Planes
  sharing a plane (normal and offset within the resolutions) and a turn share one motion.
- A cylinder or cone is rebuilt as a `Taper`: about its own axis (origin on the neutral plane, its
  frame's normal and x-axis kept so the seam and parameter directions stay), its radius is linear in
  the height along the axis, the same at the hinge (where the surface meets the neutral plane, so a
  cylinder keeps the circle there) and with the slope `tan` of the new half-angle (minus the sense
  times the axis's direction along the pull, times the angle: a boss narrows toward the pull, a hole
  widens). The new surface is a cone, or a cylinder when the slope is nought, so a cone redrafted to
  0 stands square and a coaxial cone takes the new angle. A radius reaching nought within the
  face's height range (sampled along its edges) is `NarrowsToPoint`. Tapers with one axis, hinge and
  slopes share one motion.
- The groups go to `move_each` as `Motion`s, so neighbours extend or trim as they do for a move and
  every `MoveError` (wrapped as `DraftError::Move`) and name keeping are a move's. A tangent chain of
  planes and coaxial round faces (a slot or rounded outline) stays tangent: a tilted plane and a
  tapered cylinder tangent along a generator meet along the same generator after the draft. A draft
  steep enough to fold the body fails there rather than building a bad solid. Splitting at a
  parting line is the document's (`split_faces` first, `document.md`).

# Replacing faces (`shell/replace.rs`, `shell/merge.rs`)

- `replace_faces(solid, faces, target)` puts each chosen flat face onto the target plane, keeping
  the side it faces: the target's normal is taken signed to agree with the face's outward normal,
  and the face turns about the line where its plane meets the target (by the angle between the
  normals, about `normal × target`) or, parallel, shifts along it, then a residual shift along the
  target's normal lands it exactly. Faces sharing a plane share one motion; the groups are the
  moving faces' (`moving::carrying`, `Motion::Rigid`), so neighbours extend or trim as they do for a
  move and every `MoveError` (wrapped as `ReplaceError::Move`) and name keeping are a move's.
- Refusals before building: no face `NothingToReplace`, a face not of the solid `MissingFace`, a
  curved face `NotFlat`, a target leaning `STEEPEST_REPLACING_TURN` (89°) or more from a face
  `SquareToTarget`, a target on or past the far side of the body from a face (every sampled point
  of the edges not bounding it on or outside the target) `BeyondBody`, every face already on the
  target `AlreadyOnTarget`. A face listed twice is taken once.
- Faces landing beside each other become one. The inner solid runs `Offsets::squeezing`, whose only
  difference is that a face shrinking away may end flat on the point it closes to
  (`Collapses::closes_over`), so a riser between a moved face and the target closes like any band,
  its rims joined in one edge between two coincident surfaces (`edge::offset_edge` rebuilds it as it
  lies on both). A dropped face is accepted only when squeezed flat: at least two of its neighbours
  are landing or already on the target (`squeezed_flat`), else `MoveError::Vanishes`.
- `joined_on_target` then finds, across each edge of the result, two faces both on the target with
  one outward side and in different groups (still faces being no group, so pieces of one split face
  stay apart, as do two still faces), and `merge::merged_faces` rebuilds the solid with each set as
  one face: boundary half-edges chained into loops (a vertex two of them leave is refused, as a
  pinched outline), the one enclosing positive area in the keeper's uv first (exactly one, else
  refused), coedges of other members refitted on the keeper's surface, every other loop's pcurves
  settled. At a vertex the removed edges touched where only two edges between the same faces are
  left, lines in line or arcs of one circle are joined (`joined_edge`) and that loop refitted, so a
  levelled step is a plain block of 6 faces and 12 edges. Refused merges are `ReplaceError::Merging`.
  `find_crossing` runs after merging, since coincident faces would answer it wrongly.
- Names: the merged face takes the smallest `FaceName` among the replaced faces in it
  (`MergedName::OfReplaced`), and delete face's levelling that of the still face
  (`MergedName::OfStill`, `kernel-naming.md`). A reference to the other face's name no longer
  resolves and its feature says so; an edge keeps its own name, so an edge of the absorbed face still
  resolves by name, and a joined edge takes the name of the piece beside the keeper.
- `replace_faces_onto_round(solid, faces, target)` takes a target surface that is not a plane and
  lands each round face on it (`round_landing`, `Naming::Kept`) by a shift, an offset, or a taper.
  A cylinder or cone (`Straight`: frame, radius, half angle, a cylinder's 0) onto a cylinder or cone
  of the same slope along its axis (the target's slope signed by whether the axes agree) on a
  parallel axis, a sphere onto any sphere and a torus onto one of its ring radius on a parallel axis
  shift across (a cylinder's or cone's shift square to its axis, a sphere's and torus's from centre
  to centre) and take the difference in radius as an offset (a cone's measured at its own frame's
  height and times the cosine of its half angle), signed by the face's sense so a bore and a boss
  both land. The shifted faces are one `Motion::Rigid` translation (`moving::carrying`, several only
  when all shift alike, else `ShiftsUnlike` naming the first that does not) and
  `Offsets::offsetting` adds each face's change as its distance, widening the reach by the largest
  (with no shift and no taper, `Offsets::moving_each`). A face with both is offset about its own
  axis and then carried (`Offsets::residual` pulls the point back before measuring,
  `Offsets::surface` offsets the surface before transforming it), so caps, a plate's top and a
  bore's floor re-trim as for a move; a shift that takes the face past the body's edge or through a
  wall is refused as `MoveError::Invalid` naming the face whose loop breaks.
- A cylinder or cone onto one of another slope on a parallel axis (a cylinder onto a cone, a cone
  onto a cylinder or a cone of another angle, coaxial or beside its axis) is a `Motion::Tapered`,
  draft's `Taper` built with `Taper::between`: about the face's own frame (so seams stay), radius and
  slope at its origin the face's before and the target's at that height after, the new surface
  anchored at the middle of the face's height range (`draft::heights`). Unlike a draft's, the two
  radii at the origin may differ, so no hinge is needed and a target crossing the face nowhere tapers
  it too. A target beside the axis adds a shift square to it (`Taper::shifted`): the axis and new
  surface move with it, and points are shifted before they are scaled about the moved axis and
  unscaled before they are shifted back, so one motion does both and coaxial circles and meridian
  lines are still carried exactly. Tapers alike (same axis, shift, radii and slopes) share a group;
  they go in the same `carrying` as a shift. Refused: a target reaching nought within the face's
  height range `PastApex`, and a cone onto a cone widening the other way `OpensOtherWay`,
  since the inner solid reads a cone's cap whose cone's apex moves past it as closing to that apex
  (`collapse::past_apex`). Axes not parallel are `NotParallel`, a torus of another ring radius
  `OtherRing`, a flat face `FlatOntoRound`, any other pairing (a sphere onto a cylinder, a torus
  onto a cone, a spline face) `OtherKind`.
- An edge all of whose faces share one rigid motion and that is not simply carried (a sphere's or
  torus's seam circle when the face is shifted and offset) is rebuilt on the points pulled back
  into the faces' own frame and carried forward (`edge::rebuilt_where_carried`), so the rebuilt
  circle keeps the shifted centre.
- The document takes a `PlaneReference::Face` whose face is not flat as a round target
  (`replace_face::round_target`), so the same stored reference holds both and no record changed.

# Delete faces (`shell/delete.rs`)

- `delete_faces(solid, faces)` removes faces and closes the gap by extending the faces around them:
  valid or a `DeleteError` (`NothingToDelete`, `MissingFace`, `Everything`, `CannotClose` naming the
  chosen face whose gap stays open, `Vanishes` for a kept face the closing swallows, `Invalid`,
  `Crosses`, `Cancelled`). Errors name faces of the input solid. The chosen faces are taken apart
  into components joined across their shared edges, each closed one of two ways:
  - A cap: every loop of a kept face touching the component borders only the component and is not
    that face's outer loop (a through or blind hole with its floor, a pocket, a boss with its top, a
    void shell). The component's faces and those loops are left out of a copy of the solid
    (`Capped::removed`, settled pcurves, names and origins kept), so the face the hole was cut into
    or the boss stood on closes over it.
  - A band (anything else, each face of one loop): the shell's inner solid at offset zero
    (`Offsets::still`, reach the diagonal of the deleted faces' edges) with each deleted face a
    forced collapse (`inner::healed_solid`, `Collapses::deleting`): its `across` edges vanish,
    merging their ends into vertices solved on the kept faces around them, and its two sides close
    into one edge between the faces beyond them (the shell's bands and ridges). A deleted face is
    never held to lie inside the closing as a shrinking face is (`Collapses::closes_over` skips it),
    since the gap may close outward (a convex fillet) or inward (a concave one).
- Which edges vanish is chosen per face (`candidates`): pairs of non-adjacent edges of its loop
  whose two sides lie beyond kept faces other than itself that are not parallel planes, the shortest
  across first (a fillet's or chamfer's ends), then every edge (a corner patch closing to a point, a
  chamfer's triangle or a fillet's sphere, whatever lies beyond). Combinations are tried in order,
  at most `MAX_TRIALS`, the first that builds without a kept face vanishing wins; when several faces
  fail together each is tried alone to name the culprit. Kept faces keep their names and origins
  (`Naming::Kept`), edges their names, new edges `between` their faces; `find_crossing` then refuses
  faces crossing.
- So a fillet or chamfer goes back to its sharp edge (a rim of fillets or mitred chamfers at once,
  every blend of a fully rounded or bevelled box with its corner patches),
  a hole's rim chamfer or round goes leaving the hole, a torus rim fillet of a drum goes, and a
  pocket's floor fillets go. A face whose neighbours run parallel and opposite (a box's top), a
  hole's wall without its floor and a boss's side without its top are `CannotClose`.
- A riser goes by levelling (`levelled_riser`), tried first: every chosen face has two sides beyond
  one flat face each, parallel, facing the same way, apart (`riser_sides`, two distinct across
  edges, so no seam), and neither face it joins is wholly bordered by chosen faces (`enclosed_by`:
  a boss's top or a pocket's floor, whose whole outline is chosen, stays a cap's business). With one
  pair among all the chosen faces the smaller by area moves onto the larger's plane, the lower one
  when they match; with several (a notch's two sides) the face they share moves onto the others',
  which must be coplanar. It is `replace_face`'s landing with `MergedName::OfStill`, so the merged
  face keeps the larger's name. A kept face other than the joined ones going too is `Vanishes` (one
  side of a notch names the other; `only_the_riser_went`).
- A `CannotClose` is tried once more with the chain grown from the chosen faces (`blend_chain`):
  every face reached across edges with the same `FaceOrigin::Fillet` or `Chamfer`, or, with neither
  (an imported body), the same rolling radius (a cylinder's radius, a torus's tube, a sphere's). So
  one fillet of a rim mitred at its corners, which cannot close while its neighbours stay, takes the
  rim. A chain that still fails reports the first error, naming the chosen face. Only the chosen
  faces are drawn see-through in the app's preview; the result shows the rest gone.

# Threads (`thread/`)

- `thread(solid, ThreadSpec, feature)` cuts a modelled helical thread into a shaft or bore and
  returns a valid solid or a `ThreadError`; `thread_tools` gives the tools it subtracts. A
  `ThreadSpec` holds the frame (origin on the axis at the thread's start, normal along the thread
  into the material, x axis where the groove's angle is zero), the `ThreadedFace` (`Shaft`, `Bore`)
  and its radius, a `ThreadForm` (pitch, flank half angle, root radius, axial groove width at the
  root, crest radius), the `Handedness`, the length and how each end finishes (`ThreadEnd`):
  `RunsOut` carries the groove `RUN_OUT` (1.5) pitches past the end, for an open end; `Stops` ends
  it square in the plane through the axis where its widest part reaches the end (a shoulder or
  blind bottom).
- The tool is the groove swept along the helix, built directly as a `Plan` per turn (pieces of at
  most one turn, so no face's projection lands on the wrong turn): a root and a far face on exact
  `Cylinder`s and two flanks, each a ruled rational B-spline between two helices. The helices are
  rational quadratics, `SPANS_PER_TURN` (16) per turn with double knots, whose plan view is an
  exact circle and whose axial position follows the angle within 8e-5 of the pitch, so every edge
  lies exactly on its cylinders and is a boundary row of its flank (straight pcurves). The two caps
  are planes through the axis. Where an end runs out, a piece boundary is placed where the groove's
  middle crosses that end plane, so the plane never passes a hair from a corner.
- The far face lies `FAR_REACH` (5 %) of the pitch beyond the face (outside a shaft, inside a
  bore), so flanks cross the face cleanly. A shaft wider than the crest is first turned down to it,
  and a bore narrower than the crest (the minor diameter) bored out to it, over the thread's length
  by a revolved ring (`RING_ENTITY` entities), then the groove is cut. Errors: a groove at least
  `1 - LEAST_LAND` of the pitch wide at the far face `GrooveOverlaps`, a root not inside the face
  `RootOutsideFace`, more than `MAX_THREAD_TURNS` turns `TooManyTurns`, a length its form cannot fit
  `TooShort`.
- `thread_tools_numbered` gives the same tools with every face's entity renumbered by the caller
  (`Solid::with_sides_renumbered`, `FaceName::thread` of the new number, ring faces included), so a
  hole threading several bores keeps their faces apart.
- Faces are `FaceName::thread(feature, part)` with `FaceOrigin::Side { feature, entity: part }`:
  `GROOVE_PARTS` numbers root, leading flank, far face and trailing flank 1 to 4 plus `per_turn`
  (8) times the turn from the start, and the start and end caps 5 and 6.
- Cost: an M4x20 shaft threaded its whole length takes about 0.22 s in release, an M8 bore
  12 mm deep about 0.1 s (`thread/tests.rs` prints the times). Each crest, where a flank meets
  the threaded face's cylinder, is the flank's exact row found without marching
  (`kernel-intersect.md`), a rational B-spline edge with a straight pcurve on its flank; only the
  flanks crossing the end planes are marched, so the marched steps do not grow with the length
  (`a_thread_s_crests_are_found_without_marching_however_long_it_is`, 90 for the M4x20 where it was
  3,748). The fragments are judged once per region (`boolean/`); shafts and bores of M3 to M12 are
  valid with the analytic groove volume within 1e-6
  (`shafts_and_bores_of_m3_to_m12_cut_valid_solids_of_the_groove_s_volume`), within 2e-8 of the
  marched crests' volumes. Its exact mass (`mass_properties`) integrates every face, the flanks
  and crest band stripping across v (`kernel.md`), within 2e-8 of the analytic groove.

# Coils (`coil/`)

- `coil(CoilSpec, feature)` winds a section around an axis: valid or a `CoilError`. A `CoilSpec`
  holds the frame (origin on the axis where the coil starts, normal along it, x axis where the
  angle is zero), the radius, `CoilShape` (`Round` of a diameter, `Square` of a width), the size,
  `CoilPlacement` (`Inside`, `Centred`, `Outside`: the section's middle at the radius less, at or
  plus half the size), the pitch, the turns, a taper angle (radius growing by `tan(taper)` per unit
  of rise; positive widens) and the kernel's `Handedness` (`Right` turns counter-clockwise about
  the frame normal). The section lies in the meridian plane and rests on the frame's plane at the
  start (its middle half a size above it), so the body spans the height plus the size.
- The solid is built directly as a `Plan` (`faces.rs`), the groove's construction generalised:
  pieces of at most one turn (`ceil(turns)` equal pieces, `SPANS_PER_TURN` spans each per turn), the
  section four pieces (a square's sides, a circle's quarters as rational quadratic arcs). Each side
  face is the exact tensor product of the helix's rational quadratic net (`helix_knots`, shared
  with threads) and the section piece's net: control point `(i, j)` lies at the helix angle of
  column `i`, its radial distance the column's stretch times the section point's radius plus the
  taper's radial growth there, its height the column's rise plus the section point's height, with
  weight `w_i v_j`. So every helix edge and every section edge at a piece boundary is exactly a
  boundary row or column of its faces (straight pcurves). Without a taper a square's upright sides
  are exact `Cylinder`s with fitted pcurves, as the groove's root and far face are. Caps are
  meridian planes. With a taper the radial part of a column is a conical spiral approximated the
  way the helix's rise is (exact at span ends and middles).
- Faces are `FaceName::coil(feature, part)` with `FaceOrigin::Side { feature, entity: part }`:
  `COIL_PARTS.side(turn, piece)` is `piece + 1 + 8 * turn` (`CoilFace::of_entity`: `Bottom`,
  `Outside`, `Top`, `Inside` from the section's bottom round counter-clockwise in the meridian
  plane; a round section's quarters start at its lowest point), the start and end caps 5 and 6.
- Refusals before building: non-finite values, no radius, size or pitch, fewer than
  `LEAST_COIL_TURNS` or more than `MAX_COIL_TURNS` turns, a taper at or past
  `MAX_COIL_TAPER_DEGREES`, a reach past `MAX_SIZE`, the section reaching the axis at either end
  (`ReachesAxis`), and turns closer than the section plus `LEAST_GAP` of it (`TurnsOverlap` with
  the least pitch: a square's turns apart axially or radially, a round's by the distance between
  their centres), so the shell never touches itself.
- `helix(HelixSpec)` (`coil/helix.rs`) gives the curve a coil's section point at the radius would
  follow: one `HelixTurn` per coil piece (at most one turn each), the coil's rational quadratic
  net (`faces::Motion::helix`, shared through `Winding`) over its `SPANS_PER_TURN` spans, the taper
  carried as the coil's; `HelixTurn::path_segment` keys it and winds it about the spec's axis.
  `start_angle` turns the frame counter-clockwise about its normal before winding
  (`HelixSpec::start_frame`), whatever the hand, so it moves the start without mirroring it;
  `HelixSpec::point_at` is the analytic point an angle round from the start (the app's arrows stand
  on it). Refusals as a coil's for the values it shares (a non-finite start angle `NonFinite`), a
  taper drawing it into the axis `ReachesAxis`.
- A helix's pitch follows a `PitchLaw` (`coil/pitch.rs`; a coil's is `PitchLaw::even`), carried in
  `Winding` with the taper as `spread` (radial growth per unit of rise), so radius and height both
  follow the law's rise. `HelixSpec::final_pitch` makes it `progressive`: linear in angle from the
  pitch to the final pitch over all the turns. `HelixSpec::ends` (`HelixEnds { turns, pitch, change
  }`) makes it `closed_ends`: the end pitch for `turns` at each end, changing linearly in angle to
  the pitch (to the final pitch at the far end) over `change` turns
  (`HelixEnds::with_default_change` uses `END_CHANGE_TURNS`, half a turn), so the pitch is
  continuous. Pieces are cut at the law's breaks (`faces::pieces_through`, each stretch between
  breaks in `ceil` equal pieces of at most a turn), so the law is linear across every span: span
  ends lie at the exact rise (the integral of the pitch) and the middle control at the start's rise
  plus `half · pitch(start) / 2π` (`PitchLaw::middle_rise`), which equals the end's rise less `half
  · pitch(end) / 2π`, so the legs either side of every joint match and the curve is C1 (an even law
  gives the plain coil's net exactly). `HelixSpec::height`, `point_at` (the law's analytic rise) and
  `body_start` (where the end pitch has changed) follow the law; `HelixPitch` (`ends` and
  `final_pitch`) solves the sizing: the height is the ends' turns at the end pitch plus the rest at
  the mean of the pitch and final pitch (`height`, `pitch_for` giving the start pitch, `turns_for`).
  Refusals: an end pitch or final pitch not above the resolution `NoPitch`, end turns neither zero
  nor at least `LEAST_COIL_TURNS` `EndTurns`, a change under `LEAST_COIL_TURNS` `EndChange`, ends
  taking more turns than the helix makes or leaving fewer than `LEAST_COIL_TURNS` between them
  `EndsTooLong`, and ends taking every turn of a helix whose final pitch differs
  `ProgressionWithoutBody`. `HelixSpec::table` (`PitchStop { turns, pitch }`) is a table of pitches
  by turn instead: stops at the start's `pitch` and then each row, linear between them and constant
  after the last (`PitchLaw::tabled`), refused with a final pitch (`TableWithOther`), rows not
  strictly increasing from above zero (`TableOrder`) or past the turns (`TableBeyond`, shared
  `pitch::checked_table`); `HelixPitch::table` sizes it (height the law's rise, the start pitch
  solved from the rise's linearity in it, turns by inverting the rise stretch by stretch,
  `PitchLaw::turns_for`). With closed ends the law is `PitchLaw::closed_ends_tabled`: the end pitch
  for the end turns, the change to the start pitch, the rows counted from the start of the body
  (`body_start`), the last row's pitch held to the end of the body, the change to the end pitch and
  the far end turns; rows past the body's turns are `TableBeyondEnds`. `HelixPitch` sizes it as the
  ends' rise (`2 * end_turns + change` turns at the end pitch plus the two changes) plus the table's
  over the body, and `turns_for` solves the body's turns and adds the ends'. A sweep along it keeps
  the screw motion's placement, so its section keeps the lean to the axis it starts with where the
  pitch changes.
- `spiral(SpiralSpec)` (`coil/spiral.rs`) winds a flat (Archimedean) spiral in the frame's plane:
  radius from the inner `radius` growing by `pitch` a turn, `hand`, `start_angle` and pieces as a
  helix's (`HelixTurn`s winding about the frame's normal, so a sweep or pipe follows it as a
  helix). Each span is a rational quadratic through the spiral's points at its ends with the
  spiral's tangents there (the shoulder where they cross) and through the spiral's crossing of
  the line from the chord's middle to the shoulder (`crossing`, by halving), so it is G1 and close
  to fifth order; the weights are scaled from span to span (`evenly_paced`) so the parameter's
  pace is continuous too, which a sweep's stations need to converge. The spans a turn start at
  `SPANS_PER_TURN` and double, up to sixteen times as many, until every span's radial deviation at
  four samples is within `SPIRAL_TOLERANCE` (`LINEAR_RESOLUTION`), else `Unfitted`.
  `SpiralSpec::final_pitch` and `table` give the radial growth a `PitchLaw` as a helix's
  (`radius_at` is the radius plus the law's rise, the tangent's growth the pitch over `TAU`); the
  pieces are cut at the law's breaks as a helix's, so no span straddles a change of slope, and
  `Shape` carries the spec with its law through the fit. A table with a final pitch is
  `TableWithFinalPitch`, rows out of order or past the turns `TableOrder` and `TableBeyond`.
  `SpiralSpec` is not `Copy` (the table is a `Vec`). `SpiralSpec::point_at`, `radius_at`,
  `outer_radius` and `length` (the closed form of its arc length for an even pitch, else Simpson
  over each stretch between the law's breaks) are analytic; `turns_clear_of(across)` and
  `least_pitch_for(across)` say whether a section that wide in the spiral's plane keeps its turns
  apart: the section square to the path meets the meridian stretched by `sqrt(r² + b²) / r` (b the
  pitch over a turn), worst at the inner turn and the one outside it, plus the coil's `LEAST_GAP`.
  With a changing pitch they judge the narrowest pitch (`narrowest_pitch`) against a bound holding
  wherever the turns lie: a turn's separation is at least the narrowest pitch, and the stretch is
  bounded by the widest pitch at the inner radius, so `least_pitch_for` is
  `across * sqrt(r0² + (widest / 2π)²) / r0` plus the gap. Refusals: non-finite values, no
  radius or pitch, turns out of range, a reach past `MAX_SIZE`. `coil/spiral_tests.rs` holds its
  points to the spiral, its length to the closed form, and a pipe along it to a valid watertight
  solid of the volume the screw motion's flux gives.
- `CoilSpec::volume` is the analytic volume (section area times the centroid's travel round the
  axis, the mean radius with a taper); `coil/tests.rs` holds tessellated volumes to it within 1e-3,
  a groove cut into a shaft to the half disc's, and names, hands and refusals.
