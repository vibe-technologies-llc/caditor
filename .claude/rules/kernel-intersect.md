---
paths:
  - "crates/caditor-kernel/src/intersect/**"
  - "crates/caditor-kernel/src/topology/classify.rs"
  - "crates/caditor-kernel/src/topology/classify_tests.rs"
  - "crates/caditor-kernel/src/topology/polygons.rs"
  - "crates/caditor-kernel/src/topology/isoparametric.rs"
  - "crates/caditor-kernel/src/boolean/**"
---

# Intersections (`intersect/`)

- Functions take a `SurfacePatch` (a surface and a finite uv box; periodic boxes wrap, poles accept
  any u), so booleans intersect face patches, and restrict curves to a parameter interval.
- Coincidence within tolerance is detected, never guessed: a curve in a surface or on another curve
  is an overlap interval; coincident surfaces return `SurfaceIntersection::Coincident(Sense)`.
  Sampled kinds (extrusion, revolution, spline) are also `Coincident` when sharing only part of
  their extent (`surface_surface/overlap.rs`); the grid projected onto the cheaper surface (not a
  sampled kind) is checked first, as one point lying apart decides. Before any projection, a pair
  whose grid points within the resolution of the other patch's box number fewer than the four
  shared points needed is not coincident (`reaching`), since only those can be shared.
- Clipping (`clip.rs`) does not depend on sample spacing: a piece between two outside samples is
  refined unless a bound on its path misses the patch (`PathBound::Misses`), and a piece between an
  outside and an inside sample is refined while its path turns in u or v where its bound reaches the
  patch's edge (`TurnsAtBound`): a path monotone in both holds at most one inside run, but a circle
  cutting a face's corner and grazing the side beyond it hid a short arc between the two samples.
  Ends are then bisected exactly. Guided clipping polls `interrupt::check` before every sample and
  probe; a branch's probes project from the previous probe's foot.
- Points within `LINEAR_RESOLUTION` are one point; one at a range end takes the exact end
  parameter; a closed curve's wrap point is reported once. `tangent` flags touches (no sign change,
  or parallel tangent). Clusters of roots closer than the resolution collapse to one tangent
  point, except a cluster with exactly one distinct root (a sign change) is a crossing at that
  root, so a grazing crossing is met where it crosses, and a cluster of several distinct roots
  farther apart than the resolution (a curve dipping through a surface by less than the resolution)
  is a crossing at each of them, not one touch between: a torus's equator seam passing 3.8e-7
  through its copy turned 0.25 radians, its roots 0.012 apart, was pooled at the dip's bottom,
  5e-4 off the section crossing it at both roots: `Invalid`. A curve-surface cluster holding a
  range end within the resolution of the surface and a single crossing farther than the resolution
  from it (a circle running within the resolution of a wall from its seam to where it crosses it)
  reports both, the end as a touch. Branches shorter than `MIN_BRANCH_LENGTH` are dropped.
- Every search is budgeted; exhausting one is `IntersectionError::TooComplex`. Sorting a curve
  pair's candidates into points and overlaps polls `interrupt::check` every `POLL_EVERY`
  candidates and clusters, since each costs projections onto the other curve.

## Curves

- `intersect_curve_surface` (points with curve parameter and uv, and overlaps) is analytic for
  lines, circles and ellipses against elementary surfaces (a line's quadratic against a cone keeps
  only roots on the cone's own nappe before polishing, `implicit_on_sheet`: polished from the far
  nappe, a root crept towards the near one and stopped 4.4e-7 short, within the resolution, so a
  hollow cuboid's edge was met twice 1e-6 apart and the cone's two sections through that point ended
  at different vertices, `Open`), else subdivides the curve on piece boxes (widened by a
  second-derivative sagitta within a spline span, since span hulls do not shrink), prunes by the
  surface's Lipschitz distance (a spline surface first by its span patches, `patches_miss`, which
  needs no projection: a helical crest 0.15 beside a thread flank of 286 spans cost 1.5 million
  evaluations pruned by control windows, 44 thousand by patches), brackets sign changes of the
  signed distance and minimises it for touches (Brent's method). The minimisation stops once the
  distance is below minus the tolerance (a crossing, bracketed on both sides) or above the tolerance
  by twice the curve's reach across the bracket, since the distance changes no faster than the curve
  moves. A minimum past the surface but within the tolerance is bracketed on both sides too, and is
  two roots when they lie farther apart than the resolution, else a touch: a leaf's samples step
  over such a dip.
  - A spline piece holding fewer than `MAX_TIGHT_SPANS` knots is boxed by the tight bounds of each
    span part, not the control hull of every span it touches; otherwise a helix just off a cylinder
    over hundreds of spans halves at every knot and ends `TooComplex`.
  - Within a leaf, an extrusion, revolution or spline surface is projected from the previous foot;
    a foot whose offset is not along the normal (stalled on a domain boundary, where the signed
    distance reads zero far from the surface) is replaced by the global projection, so a stale hint
    never brackets a false root. A hinted foot is also kept only while its distance stays within
    the leaf's bound: the global distance from the centre of the leaf's box (found while pruning)
    plus the point's distance from that centre, since the distance changes no faster than the
    point moves. A ray from inside a spline prism, its first sample nearest the profile's far end,
    followed that foot along a 12.6 long leaf while the wall it leaves through lay 4.3 from the
    leaf's middle, so no sign change showed and the ray reported nothing (the point read outside).
    Each bracketing and minimisation starts from the foot of the leaf
    sample bounding it: carried from the leaf's last sample, Newton settled on a true foot on the
    far side of an arched extrusion, 22 units off, and a line crossing the wall was missed.
- `intersect_curves` and `intersect_curves2` are analytic for lines and 2D circles, else paired
  subdivision and Newton on the squared distance. A cluster of candidates is reported at the one
  where the curves come closest, since Newton clamped at a leaf boundary near a grazing crossing
  stops far from where it crosses.

## `intersect_surfaces`

- Returns `IntersectionBranch`es (curve, increasing range inside both boxes, closed flag, end uv on
  both sides, tangent flag) and isolated `IntersectionPoint`s.
- Analytic (`surface_surface/analytic.rs`): a plane against a plane, cylinder, cone, extrusion or a
  torus through its axis, and cylinders against cylinders. `coaxial.rs` takes every coaxial pair of
  rotational surfaces by intersecting meridians in (r, z) as 2D curves: each point is a circle,
  tangent points tangent circles, points on the axis isolated points.
- A cylinder against a coaxial ruled flank (`ruled.rs`) is the flank's row where the flank's
  radius is the cylinder's, emitted as that exact row (`BSplineSurface::ruled_row`, a rational
  B-spline) with no marching: a thread's crest, which was 2 ms of marching a flank. The flank must
  be linear across two rows of equal weights, its other direction rational quadratic Bézier spans
  (`helix_knots`), each span of the first row a circular arc about the cylinder's axis in plan
  (ends on the radius, middle weight the cosine of half the arc, middle point where the end
  tangents meet), and the second row's plan the first's scaled by one factor, all within
  `NET_MATCH` (1e-9); the plan radius is then linear across the rows whatever the rows do along
  the axis (helices of any pitch, the turn's run-out, a coil's square face), so the row is exact.
  Sampled at three points a span it must also lie within a tenth of the resolution of the
  cylinder. A row outside the patch's v range by more than the resolution is no intersection, and
  within the resolution of its v bounds (or any test failing) the pair is marched as before. The
  row's parameter is the flank's u, so its pcurve on the flank is straight (`kernel.md`).
- A plane along a cylinder's axis to within the resolution across the window meets it in lines on
  the wall, placed where the plane stands at the window's middle so they keep within half the
  resolution of it: measured at the axis's origin, a block turned 2.8e-7 radians across a bore
  had its line 1e-6 off its face at the far end, the line was dropped and the result `Open`.
- A plane cutting a cylinder so shallowly that its ellipse cannot be made (a major radius past
  `MAX_SIZE`) is marched, never taken as missing it.
- A plane cuts a cone in the exact ellipse (or circle) only when `|n·axis| > sin α`; crossing the
  axis behind the apex means it misses. Planes at `|n·axis| <= sin α` (parabolas and hyperbolas)
  are marched; through the apex they are rulings or the apex alone.
- Two cylinders whose crossed axes lie farther apart than the sum of their radii miss, and at the
  sum (within the resolution) touch at the one point dividing the axes' common perpendicular in
  the ratio of the radii, with nothing else in common: both are answered analytically. Marched,
  the surfaces lying within the resolution over a patch round that point gave scribbled branches
  crossing each other some two thousand times, whose crossings the boolean sorted for minutes (a
  rim fillet's cylinder along a plate's opening rolling into the opening's rounded corner).
- Two cylinders of different radii whose axes cross at a distance equal to the difference of
  the radii touch at a point on the axes' common perpendicular (`analytic::touches`), where the
  intersection crosses itself (two holes flush at the top or bottom). It is handed to the marcher,
  which ends a branch exactly there when a step's chord passes within `TOUCH_SLACK` of its length,
  or stalls tangent near it. Each lobe, from the point back to it, is returned as two halves (the
  boolean splits a branch at its pooled vertices by nearest parameter, so a branch passes each
  vertex once), and the point is a tangent end the boolean pools. Without it the marcher stepped
  across the point and returned one self-crossing loop with no vertex where it crosses.
- Everything else is marched (`march.rs`):
  - Seeds come from paired subdivision of both patches, each solved by Gauss–Newton, then a sign
    scan of the distance for tiny loops (`grid_seed`). A sign change is bracketed only while the two
    ends' distances could both fall to zero along the path between them, their sum at most
    `MAX_ARC_TO_CHORD` times the chord plus twice the resolution (`bracket_reachable_root`): the
    signed distance to a strip jumps where the foot leaves its side, and bisecting that jump to the
    last bit cost the lead screw's two flanks a hundred projections each, 4 a leaf, 30 s in all.
    Near-coincident patches prune little, so pairs are budgeted at `MAX_SEED_PAIRS`. A seed whose
    normals' sine is at most `TOUCH_SINE` is a touch, not traced; it equals `STOP_SINE` (1e-6),
    since a torus and its copy turned 1e-5 radians meet at sines no larger than about the turn
    anywhere, and at 1e-5 every seed of their meridian sections was set aside, leaving each tube
    divided only at its equators. A subdivision box is apart from a spline surface when it misses
    the control hull of every span (`BSplineSurface::hulls_miss`: the hull's box, then the axis
    across the span's corner diagonals; through the span tree on a large net), from any other
    surface when its centre's projection lies farther than its half diagonal (a projection onto a
    spline off its surface is a full seed search) or, to second order, when the distance from the
    patch's centre exceeds the sine between the two normals times the patch's reach plus both
    curvatures (the other's doubled, as the curvature of its distance field) times the reach squared
    (`apart_to_second_order`). Without it a cone and its copy turned 0.03 radians, about 0.05 apart
    everywhere, never pruned a leaf and ran out of seed pairs. A cylinder patch's box is the union
    of its two end arcs' boxes, exact for a ruled surface of constant radius. A spline patch running
    across a closed surface's seam (a face widened past it) is bounded by the boxes of its pieces
    either side (`BSplineSurface::bounds`, `seam_pieces`), never the whole net, or subdivision near
    the seam would never prune.
  - A patch's subdivision (`subdivision.rs`, `Subdivision`) keeps what depends on the patch alone:
    each piece's box (for a spline its restricted control net, the costly part), centre, normal,
    reach and curvature; only whether a piece lies apart from the other surface is judged per pair.
    The boolean passes one per face to `intersect_surfaces_sharing`: a first operand's face keeps
    it while it meets the second's faces, a sampled-kind face of the second (spline, extrusion,
    revolution) for the whole imprint, so a lofted blend's spline faces are boxed once whatever
    the faces they meet. A subdivision of another patch, or past `MAX_KEPT_PIECES`, starts again.
    Sharing never changes a result, only what is evaluated again.
  - A leaf's closest approach within the resolution that `refine_contact` cannot bring onto both
    surfaces seeds nothing unless its normals' sine is at most `TOUCH_SINE`: the surfaces come near
    and do not meet there, and marching from it collapsed on its first step (`Unfollowable`), as
    4.7e-7 apart, sine 8.6e-5, beside the lobes a sphere 1.6e-4 off centre leaves along a torus's
    inner equator. Onto both means within `MET_GAP` (1e-9), not the 1e-7 `refine_contact` accepts,
    since a contact that stalls at a positive closest approach is accepted all the same: a sphere
    lying along a torus's inner equator 1.3e-5 off its axis (survey seed 1963) overlaps it in a lens
    whose ends close in turns 4e-6 across, and beyond each end the surfaces stay within 3e-8 of
    each other for 0.008 along the equator; a leaf there refined to a contact 2.9e-8 apart (sine
    1e-5, where every real seed lies within 5e-13) and its march collapsed on its first step.
  - Surfaces touching at an isolated point (elliptic contact: a ball on a cylinder, in a bore or on
    a torus, a torus against a cylinder, a spline bump under a plane) lie within the resolution
    over a patch round it, where seeds have sines near 1e-4, far above `TOUCH_SINE`; marched, they
    scribbled branches crossing each other thousands of times or failed `Unfollowable`. Before
    tracing, every seed (and arrangement hint) with a sine at most `TOUCH_SEARCH_SINE` is tried as
    one (`isolated.rs`): the difference of the two surfaces' second fundamental forms must be
    definite (`SeparationForm::definite`), first at the seed and then where `parallel_normals`
    from it lands within the resolution of both surfaces; the ring at `reach` (where that form
    parts them by four times the resolution along its weakest bend) must turn at most
    `MAX_RING_BEND` on either surface (twice that at the seed, a cheap test that keeps
    near-coincident surfaces, which bend apart too weakly, off the Newton solve) and hold the
    seed; and the surfaces, sampled round that ring, must lie apart beyond twice the resolution
    on one side all round (`closes_round`). The polished point is then one tangent point
    (reported only inside both patches), and every seed or hint within its reach is set aside.
    Surfaces apart or overlapping by less than the resolution there touch the same way, so a leaf
    whose closest approach cannot be refined onto both surfaces seeds when it is such a touch.
  - Arrangement points lying on both surfaces (an edge of one solid piercing a face of the other)
    are also seeds (`intersect_surfaces_sharing`), so a short branch near a patch corner is found
    when no subdivision leaf seeds it; a failing hint is ignored.
  - A seed is already on a branch when it lies within `ON_BRANCH` of the nearest point of a traced
    curve over its whole domain (`closest_parameter`, which looks only at the segments whose hulls
    may hold the nearest point), not of the segments about its two nearest nodes: that lens's two
    long arcs run 0.012 apart with nodes 0.14 apart along them, a seed on one arc found both
    nearest nodes on the other, and each such seed traced a stub over the arc already traced, so
    the faces were split along overlapping edges and the intersection was `Empty`.
  - Branches march both ways from each seed not already on a branch, stop exactly on the box
    boundary, close loops through the seed and end where the normals become parallel (tangent
    points). A branch stalling as its normals' sine falls below `STOP_SINE` ends at the point
    where they turn parallel (`touch_at_stall`, `parallel_normals` from the stall) when that lies
    within the resolution of both surfaces and either ahead, beyond the resolution, within a step
    and within `MAX_TURN` of the heading, or on the last step's chord (within `TOUCH_SLACK` of its
    length), which then replaces the stall: a torus and its copy turned 1e-4 radians meet in sines
    below it over 0.022 either side of where their equators touch, a step about 0.2 long lands
    past that point as often as short of it, and a meridian section stalling there, or an equator
    section jumping on to it across the forward march's stretch, left the tube undivided by it.
    A branch stalling with no such touch marches on until the sine falls below `FAR_STOP_SINE`
    (1e-8) before ending: a torus and its copy shifted 1e-5 along X meet along the meridians at
    ±90° in sines below `STOP_SINE` from about 45° off the equator to the top and bottom circles
    they cross, those crossings lie 1.5 along an arc turning past `MAX_TURN`, and the meridian
    sections ending at the stall left the difference `NonManifold` and the union and intersection
    6e-4 off in volume.
    A loop the backward march closes is that loop, whatever the forward march did: the forward
    one can stall at a tangent point the backward one passes through (a torus and its copy turned
    1e-4 radians), and joining the two traced the loop and the stall's stretch again.
    A step landing on a branch already traced ends instead at a tangent end of an earlier branch
    lying on its chord (`tangent_end_between`, the chord test `touch_between` uses): turned 1e-5
    radians, a torus and its copy meet in sines below `STOP_SINE` over about 0.3 either side of
    where their equators touch, and an equator or meridian section seeded on its far side stepped
    across that point unseen and merged into the section beyond it, ending 0.3 past it.
  - A node where the normals are parallel (sine at most 1e-9, a tangent end) takes the null
    direction of the difference of the two surfaces' second fundamental forms nearest its chord
    (`crossing_directions`, within `MAX_SEGMENT_TURN`), the exact direction a branch leaves a
    point where the surfaces touch, rather than the chord to its neighbour: that chord was 4.4e-5
    off at the end of a torus's equator section, more than the trace's `ANGLE_TIE`, while the
    section and the copy's seam leave that point 6.5e-6 apart, so the face was traced round the
    wrong side of the sliver between them (`Split`).
    `end_on_boundary` drops contacts that slipped past the boundary within the inside test's slack,
    so a branch never ends with a backward hook whose node tangents point against the curve (which
    turns the boolean's trace the wrong way at that vertex).
  - A step's predicted uv moves by less than a period (`within_a_turn`, the same point on the
    surface): heading sideways just off a sphere's pole, 1e-14 from it, the tiny speed in u made u
    about 3e12, where a double cannot hold a change smaller than 5e-4, so the solves stalled a short
    way out and the branch failed `Unfollowable`; whether a seed lands that near a pole turns on the
    last bit of `cos`.
  - A step whose solve on the plane ahead fails while its predicted uv lies outside the patches
    first tries ending exactly on the boundary it crosses (`boundary_within`: the bound solved as
    a parameter constraint, ahead of the current point, not a pole, turning at most `MAX_TURN`
    and hugging the chord), before the carried projections and halving. Without it a branch
    running off a spline face that spans its whole surface (a loft's) crept up on the domain end
    through some twenty halved steps, each projecting onto the spline from off its domain. A
    branch whose crossing lies within the resolution of its current point is already on the
    boundary it heads through (an arrangement hint on a patch edge marching outward): the step
    collapses at once and the branch ends there, rather than halving down to `MIN_STEP`. A branch
    seeded a hair past a bound, within the patch's parameter slack (a seed at a corner where
    two faces of one solid meet only at a vertex, as in `find_crossing`), heads out through that
    bound at no distance, so it ends there rather than failing `Unfollowable`.
  - A step that collapses where the branch runs off a bounded surface ends on the boundary ahead,
    at a pole (a cone apex on the other surface) ends there. Otherwise, where the normals' sine is
    at most `HAIRPIN_SINE` (1e-4), the branch may be turning back in a hairpin tighter than its
    steps can follow, and it hops to the other arm (`hairpin_hop`): from the latest contact where
    that arm lies twice the sine's share along the separation form's steepest bend over that bend
    away (`SeparationForm::steepest_bend`, at most `MAX_HOP`, eight resolutions), solved on the
    plane square to the heading through the contact from that far across, heading back against it,
    and with the chord between them within `HOP_STRAY` (a tenth of the resolution) of both
    surfaces; at most `MAX_HOPS` times a march. A sphere lying along a torus's inner equator 1.9e-6
    off its axis (survey seed 4092) overlaps it in a lens 12 long whose ends turn back in hairpins
    6.4e-7 across, where the surfaces lie within 1e-12 of each other; steps short enough to turn
    there were shorter than the contacts' scatter, and every march collapsed. The lens is one
    loop, hopped at both ends, as it is 1.3e-5 off (seed 1963), where its ends turn 4e-6 across and
    are followed. In-plane offsets under about 1e-6, a lens shallower than the resolution, still
    fail `Split`. Any other collapsed step, and a branch longer than the step cap, fails as
    `Unfollowable`.
  - Contacts settle by the normals' sine: `refine_contact` stops at a gap of `NOISE_FLOOR` (1e-13)
    of the coordinates' scale where the sine is at least `SHARP_SINE` (1e-3), and below it at that
    floor times the sine over `SHARP_SINE`, no lower than `ROUNDING` (four ulps), since a gap g at
    sine s leaves the contact g/s across the curve: 3e-7 at the lens's hairpins above. A step lands
    only on a contact on both surfaces within `MET_GAP` (`Tracer::on_both`), never on a near miss
    the solver stopped at within `CONTACT_ACCEPT` (1e-7): past the lens's ends the surfaces stay
    within 1e-7 of each other for 0.2 along the equator, and steps landing there collapsed.
  - A step is accepted only when the points at a quarter, half and three quarters of its chord (on
    planes normal to the heading) lie within `MAX_SAGITTA` of the chord, so a step cannot jump
    across the neck between two nearby branches (the middle alone missed a jump between the tips
    of two U-shaped branches), and only when the branch's own direction at each of those points
    stays within `MAX_TURN` of the heading (`heads_along`): where two branches nearly cross (two
    cones whose normals come within 0.004 of each other), their arms lie within the sagitta of a
    chord straight across the neck, and only the direction there, swinging round between the arms,
    shows the step left its own branch. A branch keeps its orientation, the sign taking the
    normals' cross product to its heading, which cannot change along an arm whose normals never
    turn parallel: a step landing where the opposite sign heads on is taken only when the normals
    turn parallel between where the surfaces meet (`parallel_normals`, Newton for a point under
    which the other surface lies along both normals, within the resolution and the step of the
    chord's middle), as a branch passing through a tangent point does (Viviani's curve). Two tori
    turned across each other near where their equators meet have arms passing within a step of
    each other there, and a step from one arm onto the other ahead passed every chord check. Only
    surfaces meeting there within `PASSING_GAP` (the square of `STOP_SINE`) pass through: farther
    apart the normals never turn parallel on the curve, whose sine stays above `STOP_SINE` round the
    neck, so the march halves its step and follows the arm round. Two frustums whose walls turn
    parallel 3.1e-7 apart were stepped straight across, each arm hopping to the other, and the
    Hermite segment over the neck had no point on both surfaces across its middle (`Unrefined`). A
    step landing outside the patches whose exit lies behind the current point is retried at half
    length, so a branch dipping into a patch for less than a step is followed. A step landing inside
    whose points across its chord (the quarter, half and three quarters `hugs_chord` solves) leave
    the patches ends the branch where it leaves, at the exit towards the first of them outside
    (`Step::leaves_through`), so a branch never spans a stretch outside its patch: a holed block's
    side cut a torus 1.8e-3 past the side's top edge over 0.17 of the tube's top, a step from one
    side of that stretch landed on a branch already traced beyond it, and the joined branch, clipped
    to the patch, ran 0.12 along that branch (`Split`). A stretch outside shorter than a quarter of
    the step slips between those three, so each bounded coordinate of both patches is also followed
    across the step as the cubic matching its values and its slopes along the headings at both ends
    (`excursion`, `hermite_peaks`); where that cubic peaks past the patch's bound, the branch is
    solved across the chord there, and lying outside it is where the step leaves. A torus dipping
    3.1e-4 under an extruded spline's bottom edge over 0.072 (survey seed 5838) left the side face's
    patch, widened 1e-4, from 0.004 to 0.066 along a step of 0.32 starting where the section
    crosses that edge; the forward march leapt the dip and ran round the whole section to the bound
    the backward march also ended on, so the face had the section's rising arm twice and failed
    `Split` in every operation.
  - A branch whose `IntersectionCurve` cannot be refined fails the intersection as `Unrefined`
    (`kernel.md`); the boolean takes its point as the error's site, so the curve is named where it
    strays instead of the solid failing validation. A branch whose contacts collapse to too few
    distinct points is dropped.
  - Every branch is clipped to both patches over only the spans reaching the window the patches
    share, so a long curve through a small face is found there. A marched branch that is a line,
    circle or ellipse within half the resolution is returned as that curve (`recognize.rs`).

# Point classification (`topology/classify.rs`)

- `classify_point` (`SolidClassifier` to reuse per solid) gives `Inside`, `Outside` or
  `OnBoundary(face)` exactly, or `Undecided` when every ray was ambiguous (a boolean then tries
  the fragment's other points), never a guess. A point on a face's surface and inside its boundary
  is on it; otherwise rays from a fixed list of directions are intersected with each face's
  surface and the nearest crossing's outward normal decides. A ray that grazes, is tangent, lies in
  a face, or meets an edge or vertex no farther than its nearest clean crossing is discarded for
  the next.
- `point_in_face(face, uv)` uses the pcurve polygons by parity over every periodic shift that brings
  the point into the face's uv box (at most `MAX_PERIOD_SHIFTS`, 4096, nearest first), since a curve
  winding many times round a pole or periodic surface (a thread's root, healed from a strip per
  turn) carries uvs many periods away. Near the boundary it uses the exact edge (the side of the
  nearest non-seam coedge, or of both coedges at a vertex: convex corners need both); within
  `LINEAR_RESOLUTION` of an edge it answers `OnBoundary`, while `exactly_inside_face` gives the side
  even there. At a cusp (the coedges' tangents opposite within `CUSP_SINE`), where the sign of the
  turn is rounding noise, a point nearest the vertex lies past the tip: outside when the face is the
  spike between the curves, inside when the spike is a notch in it, told apart by which curve bends
  farther to the left of the arriving tangent `CUSP_STEP` of the way along each (`Cusp`). A concave
  fillet's spandrel ends in such a tip where its round meets a wall it is tangent to, and the point
  1e-4 past it (the widened patch's end) read inside, so a fill meeting its neighbour at the tip
  pooled a vertex there that split the wall's edge and the round's, the boolean then cut the round
  with the wall's piece lying within 2.5e-9 of it (`Split`). Seams bound nothing (the face lies on
  both sides), so a point within the resolution of a seam edge and away from every other edge is
  inside: parity there sits on the seam's own polygon edge and answered either way, losing the
  vertex where two holes' axis-aligned seams cross. The classifier keeps a tree of face boxes
  (`box_tree.rs`) and each face indexes its boundary on first use (`PolygonIndex`,
  `topology/polygons.rs`): building is linear, a query logarithmic in the face's boundary.
- `classify_boundary_point(point, normal)` adds `Coincident { face, sense }` for a point on a face
  with a parallel normal, and `Touching(face)` otherwise. `classify_fragment_point` also requires
  the two elementary surfaces to be the same surface, so a plane tangent to a cylinder along a
  line is touching, not coincident.
- `Solid::isoparametric_runs(face, along, lines)` (`topology/isoparametric.rs`) gives a face's
  parameter lines: `lines` (at most `MOST_ISOPARAMETRIC_LINES`) values of the other parameter
  spaced evenly strictly inside the uv box, each sampled `SAMPLES_PER_LINE` times with
  `point_in_face` of a one-face classifier (`SolidClassifier::of_face`); a line through a hole is
  split into runs, each end bisected to the boundary. It polls the interrupt once a line
  (`IsoparametricError::Cancelled`).
- `ray_view(origin, direction, own)` asks whether anything covers a ray, for hidden lines
  (`kernel-hidden-lines.md`): any hit or overlap on or inside a face past `RAY_TOUCH`, stopping at
  the first; graze and edge hits count, since what stands only coincident behind a line is hidden,
  and a ray failing on a face is `Undecided` only when nothing else covers it.
- `first_crossing(origin, direction, beyond)` casts one ray the same way: the nearest clean
  crossing past `beyond` (face, distance, whether the ray enters), `Nothing`, or `Undecided` when a
  graze, tangent, overlap or edge comes no later. Hits up to `beyond` are ignored, so a ray may
  start on a face.
