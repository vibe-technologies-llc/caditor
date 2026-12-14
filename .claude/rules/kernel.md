---
paths:
  - "crates/caditor-kernel/**"
  - "crates/caditor-geometry/**"
---

# Kernel

- Own B-rep kernel, no truck or OpenCascade; depends only on `caditor-geometry`.
- `caditor-geometry` is the f64 vocabulary under it and every crate above: `glam` aliases
  (`Point3`, `Vector3`, `Rotation3`), `Plane` (origin, normal, x axis, orthonormal), `Ray`, `Aabb`,
  `Aabb2`, `RigidTransform`, `RigidTransform2` and `Similarity` (rigid motion with a scale and an
  optional mirror). Its only tolerances keep frames orthonormal; model tolerances are the kernel's.
  `Plane::with_x_axis` rejects its x direction from the normal a second time when the first leaves
  them further from square than `Plane::from_frame` keeps, so an x direction nearly along the
  normal still gives a frame that saves and loads to the same bits. `Plane::new`,
  `Plane::with_x_axis`, `Plane::from_frame` and `Ray::new` all refuse a non-finite origin.
- `caditor_geometry::larger` is the binary maximum that keeps a NaN where `f64::max` drops it: a
  largest value taken as `.fold(0.0, larger)` stays NaN when any input is, so the `is_finite` or
  size check that follows it refuses instead of seeing a smaller number. The kernel, document,
  file, lettering, render and the sketch geometry take their largest values this way outside tests;
  what is left is in `docs/BUGS.md`.
- Transcendental maths comes from the pure-Rust `libm` crate through `caditor_geometry::Maths`
  (`x.sin_libm()`, `atan2_libm`, `hypot_libm`, `powf_libm`, `cbrt_libm`, and so on), never from the
  C library `std` calls: glibc and the Windows UCRT round `sin`, `cos`, `atan2` and the rest
  differently in the last bit, and a near-tangent boolean can turn on it, so Linux and Windows
  would disagree on which solids combine. The geometry crate takes `glam`'s `libm` feature for the
  same reason, so its rotations, `from_angle` and `angle_between` follow. `clippy.toml` in
  `caditor-geometry` and in `caditor-kernel` lists every `f64` method of that kind under
  `disallowed-methods` (the workspace denies `disallowed_methods`), so clippy refuses `x.sin()` and
  `f64::sin` there and names the replacement. Those two crates carry their own `clippy.toml`, which
  replaces the workspace one for their files, so a change to the root file's settings is made in
  all three. The methods IEEE specifies exactly (`sqrt`, `abs`, `floor`, `round`, `trunc`,
  `rem_euclid`, `to_radians`, `to_degrees`, `mul_add`) and `powi` (compiler-builtins' repeated
  multiplication, the same on both platforms) stay `std`. Only `f64` is covered; other crates keep
  `std` maths. Dependencies keep their own: `spade` takes a `sin` of its refinement angle limit and
  a `powf` in its interpolation.
- Operations return a valid solid or an error naming what failed; iterations are bounded and
  constructors reject non-finite and degenerate input with a `GeometryError` each.
- `LINEAR_RESOLUTION` is the one absolute length tolerance; `ANGULAR_RESOLUTION` moves a point at
  `MODEL_EXTENT` by it; `MAX_SIZE` bounds radii and extents. `SamplingTolerance` (chord, angle)
  drives sampling; `MeshQuality` scales it to a solid's extent (`kernel-tessellation.md`).

## Cancellation (`interrupt.rs`)

- `interruptible(interrupt, work)` installs a per-thread check; every loop that can run long polls
  `interrupt::check`. A new long loop must poll.
- Each operation's error has a `Cancelled` variant, and a nested cancellation becomes the outer
  one's (a cancelled pcurve fit is `BuildError::Cancelled`, not a missing pcurve). A boolean, shell
  or blend failing for any reason while its interrupt is set reports `Cancelled`
  (`BuildError::interrupted` covers validation).
- A classification or `first_crossing` whose ray intersection is cancelled answers `Undecided` at
  once; its caller's next poll reports the cancel.
- The document installs its `CancelToken` around evaluation and meshing; export around meshing and
  STEP writing; import around reading STEP and meshes. `check_interrupt` lets a crate above the
  kernel poll the same check, and `current_interrupt` lets work fanned out to other threads
  install it there.
- Tests bound an operation by its interrupt polls (`test_support::polls_during`), which are
  deterministic and count work from every thread, or by `tally` units for what has no poll: box
  tree nodes visited, intersection-curve segments handed to a closest-point search, half-edges of
  the cycles `Arrangement::contains` tests, and the boolean's faces meshed for validation, loops
  meshed and fragments judged by sampling (`tally::measure_judged_fragments`), and steps marched
  along surface intersections (`tally::measure_marched_steps`). Never by time
  (`rust-style.md`).

## Helper threads (`fan_out.rs`)

- Every fan-out onto scoped threads draws its helpers from one process-wide budget,
  `HelperThreads::take`, which starts at the available parallelism less one and hands back what it
  took when dropped; the work runs on the calling thread when nothing is spare. Kernel fan-outs
  (`fan_out::both`, `each_in_order`, `crossing.rs`'s `probed`), the STEP reader's solid builds and
  `caditor-file`'s `in_parallel` and DXF flattening all take it, so recompute workers each
  tessellating, or tests running side by side, share the cores instead of each starting one thread
  per core. Results never depend on how many helpers came: work is taken by index and put back in
  order.

## Curves and surfaces

- `Surface` boxes its extrusion, revolution and B-spline variants, so it is sized by a cone or
  torus and a `Face` stays small (`faces_and_their_geometry_stay_small_with_large_surfaces_boxed`
  bounds `Face`, `Surface` and `Curve`); build one with `Surface::from`. `Curve`'s variants are
  close in size and unboxed. `Solid::owned_size` counts each boxed surface (`Surface::boxed_size`).
- `Curve` and `Curve2` share one `BSpline<P>` and generic sampling, length and closest-point code.
  Lines run by arc length, circles and ellipses by angle in a `Plane` frame, splines over their
  knots; reversal maps t to `reversal_pivot() - t`.
- `CurveDerivatives::curvature` (and `Curve::curvature`) is the curvature vector: towards the
  centre, length one over the radius, zero on a line, `None` at zero speed. An intersection
  curve's is its Hermite segments', so approximate.
- Closest points and `project` take a hint: the search refines near it first and samples the whole
  range only when that foot is not within the resolution; the hint's foot is kept unless another is
  closer by more than the resolution, so self-crossing profiles project consistently.
- Whole-range searches are pruned by box trees, built on first use and shared by clones: a spline
  of at least `MIN_PRUNED_SPANS` spans samples only runs of spans whose control hull comes no
  farther than the nearest any hull reaches (`BSpline::nearby_runs`); an extrusion or revolution
  whose profile has at least `MIN_INDEXED_SPANS` spans indexes its span hulls
  (`surface/profile_spans.rs`); an intersection curve of at least `MIN_INDEXED_SEGMENTS` node
  segments indexes its segments' hulls and keeps the length travelled to each node, so its length
  is a difference and two partial integrals.
- Surface `project` returns the periodic representative nearest the hint, else the principal one in
  [0, period). A spline surface seeds from three samples per knot span (capped at 48 a direction);
  a net with more spans also keeps a box tree of span hulls, and a point no seed reaches within the
  resolution is sought from a few samples in each span whose hull comes nearer than half the best
  foot so far (`SPAN_SEARCH_SHARE`), nearest hull first, stopping at the first one farther
  (`spans_near`, at most `MAX_SPAN_SEARCHES`); hulls not holding the point count only within
  `OUTSIDE_SHARE` of the net's size, and at most `MAX_OUTSIDE_SPANS` of them. A point just beyond
  the side of a strip winding many turns (a thread flank) lies in no hull, and its seeds' foot was
  a whole turn away. Refining is Newton on the squared distance, Gauss–Newton when the Hessian
  is not positive definite; a one-direction step is taken only when the other direction's term is
  zero, never negative (that stuck projections on a spline's corner).
- `Surface::project_near` is the foot Newton reaches on a spline from the hint, placed as
  `project` places it, when that lies within `NEAR_FOOT_REACH` (0.01) of the point, else `project`
  with the hint; it is `project`'s answer whenever the search would keep the hint's foot, without
  the search, which on the lead screw's flanks cost about 265 evaluations against about 11. Tracing
  an intersection curve (`rough_contacts`, the probes `assess` solves from) and STEP healing's gap
  check (`farthest`) use it; anything wanting the nearest foot of the whole surface uses `project`.
- A span net also keeps, built on first use, each span's own Bézier patch (`surface/bezier.rs`,
  the span's control window restricted to it): its box and its slab between the planes of its
  corners' diagonal normal hold the span far tighter than the window, which reaches over
  `degree` neighbouring spans. `patches_miss` prunes by them (curve–surface intersection), and
  `patches_apart` tells two splines apart by them.
- Splines reach `MAX_SPLINE_DEGREE` (25). Evaluation keeps its basis tables on the stack at the
  width the degree needs (`CUBIC_WIDTH`, `NARROW_WIDTH` up to degree 9, `WIDE_WIDTH`).
- `BSpline::interpolating` passes a clamped spline through points at chord-length parameters
  (banded solve, no pivoting); `interpolating_at` does it at given increasing parameters so grid
  rows share knots (the STEP reader's fitted offsets).
- `BSpline::restricted` is the exact piece over a range, by knot insertion in homogeneous
  coordinates (drawing export uses it). `BSpline::restarted_at` traces a closed spline (ends within
  the resolution) from a parameter round to it again, joining the two restricted pieces C0.
  `BSplineSurface::restricted` is the same over a uv box, `side` gives a side as a curve,
  `extended_evaluate` continues the boundary spans' polynomials past the domain for closest points
  that must not clamp, and `extended` makes that continuation a surface: each open side not a pole,
  nor within a given distance of its opposite, grows by a fraction of its boundary span, shrinking
  the reach while a weight would turn non-positive.
- `BSplineSurface::bent_side` refits one side (`SideBend`): the side curve, with the requested
  knots (snapped to an existing one within `KNOT_SNAP`) and a C0 knot at each interior pin, is
  fitted by banded least squares to sampled `BendTarget`s, pins and held corners fixed and the
  displacement smoothed; spans missing a strict target are halved up to `MAX_REFINEMENTS` rounds and
  `MAX_SIDE_CONTROL_POINTS`. Only the side row moves, so the surface changes only across its first
  span from the side. A linear side is raised to cubic first. A side closed around holds its ends
  as one point, pinned to whichever end a pin names, so the surface stays closed. A seam or pole is
  `BendError::Unbendable`.
- Lengths are compared through `is_longer_than` (chord, then seed polyline, then the integral) and
  capped with `length_up_to`; building, validation, imprinting and profile arrangement never
  measure a whole spline to compare it with a tolerance. Tracing bounds candidates at a vertex by
  the seed polyline (`polyline_length_up_to`, polling every `SEEDS_PER_POLL` seeds), shortest chord
  first, each capped by the shortest so far.
- `Curve::Intersection(IntersectionCurve)` lies on two surfaces it carries, within
  `INTERSECTION_TOLERANCE`. Building one halves each Hermite segment at the point on both surfaces
  across its middle until the points across its middle and quarters lie within the tolerance and its
  tangents turn at most `MAX_SEGMENT_TURN`; the middle alone passed a segment bowing to opposite
  sides of it, found only by validation as `EdgeOffSurface`. A segment that cannot be halved (no
  point across its middle, that point at one of its ends, `MAX_REFINE_DEPTH` or `MAX_NODES`) is kept
  only when those three points lie within the tolerance of both surfaces, else building fails as
  `IntersectionError::Unrefined` with the farthest point, its distance and the `RefineStop`.
  Segments within twice `LINEAR_RESOLUTION` are kept. `IntersectionCurve::through` rebuilds one from
  rough points (an imported edge off its faces) and is the only path that follows surfaces that
  merely touch (a tangent fillet edge). `through_to_its_ends` also ends exactly on its first and last
  rough points when both surfaces hold them within `PIN_REACH`: on surfaces crossing nearly
  tangentially, a vertex on both can lie far across from their true crossing.
- A spline surface whose first and last rows or columns meet is periodic there (C0 suffices). A row
  collapsed to a point is a pole; a column cannot be, so importers transpose and flip the face.
  Singularities are always `Pole`s (sphere poles, cone apex, a revolution profile ending on its
  axis); a point within the resolution of one takes the hint's u, and the pole's v when that u
  alone would move its foot past the resolution (a block's circle 7.1e-7 from a sphere's pole read
  1.03e-6 off the sphere, `Surface::project`).
- u is the angle around the frame normal on rotational surfaces; v: cone slant distance from its
  reference circle, sphere latitude, torus tube angle, revolution profile parameter; an extrusion
  is (profile parameter, distance). du × dv points outward on every elementary surface.
- A `Torus` takes any positive radii: a tube wider than its ring radius is a spindle torus whose
  points past the axis are the self-crossing lemon. Faces on one stay on the outer side, where
  parametrization, normal and projection are a ring torus's; `revolve` makes one only for an arc
  clear of its axis, and the coaxial intersection skips meridian points past the axis.
- A `Revolution`'s profile must lie in a plane through its axis, else
  `GeometryError::ProfileOutsideMeridian` (`project_seed` relies on it; STEP import refuses a skew
  `SURFACE_OF_REVOLUTION` with it).
- `same_surface` gives the `Sense` between coincident surfaces' normals: analytic for elementary
  pairs, sampled for an extrusion, revolution or spline (7×7 grid, plus for a spline surface one
  sample per control point at its Greville abscissae, at most 64 a direction, so one control
  point's bump cannot hide).

## Topology

- A `Solid` is an arena of typed ids built by `SolidBuilder::build`, which validates. An importer
  whose geometry does not validate may still mesh what it built (`SolidBuilder::unvalidated_mesh`,
  a `FaceMesh` naming the face of each triangle) for `faceted_solids`; the unvalidated arena never
  leaves the builder.
- A coedge's pcurve is a uv polyline carrying each sample's edge parameter, exact ends, chords
  within its tolerance in space, continuous across seams. A fitted pcurve's tolerance is
  `PCURVE_TOLERANCE`, or half of how far the edge bows from the chord between its ends when less
  (never below `LINEAR_RESOLUTION`), so a nearly straight short arc keeps an interior sample.
  Fitting halves a step whose ends, or whose middle against either end, lie more than a quarter
  period apart on a periodic surface: a cone's section passing near its apex winds most of a turn
  within one of an ellipse's π/4 seeds, and with the ends alone the pcurve went round the short way.
  It also halves a step whose uv chord, carried onto the surface at either end, points against the
  edge's direction there (`heads_back`, away from poles): a hollow cuboid's face 0.044 from a
  cone's apex, nearly parallel to a ruling, cuts it in a section sweeping 5.3 radians round the
  apex between the ends of one 0.43 long piece, whose middle and ends all lay within a quarter
  period of each other the short way round, so the pcurve jumped a period at the apex (`Split`).
- A spline edge that is a side of its face's spline surface (neither direction periodic; same
  degree and knots, control points within `SIDE_MATCH`, weights alike, either way round) is
  fitted as the straight pcurve along that side without sampling (`pcurve::along_side`), exact
  since the side's parameter is the surface's: a loft's rows and a fillet's feet and joint arcs,
  whose many spans would otherwise each take six seeds and their projections. On a ruled spline
  (linear across two rows) an edge that is an interior row (`BSplineSurface::ruled_row`, the rows'
  homogeneous blend, matched the same way from where its first control point lies on an end
  ruling) is the straight pcurve along that row: a thread's crest on its flanks.
- Geometry data is shared, never copied: pcurve samples, spline knots, control points and weights,
  a spline surface's net and an intersection curve's nodes are `Arc` slices, so cloning is a
  pointer copy and successive solids share what an operation did not change. Anything producing a
  changed copy builds new data; one that would change nothing hands back the same data
  (`Pcurve::with_ends` and `shifted`, `refined_within` inserting no sample, `BSpline::map_points`
  and `with_points` keeping knots and weights, `Solid::mapped` keeping every pcurve whose edge and
  uv maps are identities). `Solid::approximate_size` counts shared data in full in each solid
  holding it; `owned_size` is the solid's own arrays and `shared_buffers` reports each reached
  `Arc` as a `SharedBuffer` of address and bytes, so a caller holding many solids counts each
  buffer once.
- What a pass would walk a pcurve's samples or evaluate an edge's curve for is kept beside them and
  travels with them: a `Pcurve` holds its samples' uv box, polyline length and shoelace sum
  (`uv_bounds`, `polyline_length`, `swept`, made by every constructor from the samples in order,
  so a pcurve sharing another's samples shares them too), and an `Edge` its curve's box over its
  interval (`Edge::bounds`, made by `SolidBuilder` and redone by transforms and mapping; a plan edge
  may hand one in, `Plan::bounded_edge`). A face's uv box, a loop's area and perimeter, a
  solid's `outline_box` and every edge box a boolean or validation asks for are then sums over
  coedges and edges rather than samples and curve evaluations, and stay with what a boolean
  carries. `SolidClassifier` builds a face's boundary boxes and polygon index only when that face
  is first asked about, and the index builds a loop's segments only when a query's ray reaches
  the loop's box, so a classifier of a body asked about one face pays for that face's loops near
  the query. `tally::measure_visited_samples` counts samples handed out by `Pcurve::samples` and
  `tally::measure_boxed_curves` curves boxed by `Curve::bounding_box`.
- A face's first loop is its outer one; loops run counter-clockwise about the face normal. A face
  wrapping a periodic surface has a seam edge used twice in its loop, opposite senses, one period
  apart in uv.
- Poles have no degenerate edges: the pole is a vertex, the uv loop closes along the pole line
  between the two coedges meeting there, and a pcurve end at a pole takes its v exactly. A seam
  that runs out to a pole and straight back mid-loop (a screw's cone tip) has its return set one
  period over and the later coedges carried along (`SolidBuilder::align_seams`).
- `Solid::bounding_box` is a bound, not an estimate: the box of edges and vertices, widened by each
  doubly curved face's interior extremes. Sphere and torus extremes are closed-form
  (`torus_extremes`) and count when inside the face; every other extreme of those faces lies on an
  edge. A torus whose axis is the box axis has a ring of extremes, sampled (`RING_SAMPLES`).
  Revolution and spline faces add `patch_bounds` of their uv box (loose, never short).
  `interference` answers `Apart` from this box, so it must never fall short.

## Transforms (`mapping.rs`, `topology/mapping.rs`)

- `RigidTransform` moves geometry and leaves every parameter alone (`transformed`, which refuses a
  non-finite vertex as `NonFinite` and one past `MAX_SIZE` as `BeyondMaximum`, as `mapped` does); a
  `Similarity` goes through `Solid::mapped`, which keeps every face, edge and vertex name and
  returns a validated solid or a `TransformError`.
- Each curve and surface maps with an affine change of its parameters: lines and intersection
  curves run by length, so their parameters scale; a mirrored circle or ellipse flips its frame
  normal to keep its parameter; a mirrored plane negates v and a mirrored rotational surface turns u
  back (`2π − u`), so du × dv stays outward. A face whose uv map keeps its orientation under a
  mirror (extrusions, spline surfaces) reverses its sense instead. A mirror reverses every loop:
  coedge order, senses and pcurve samples.
- `Curve::similar` and `Surface::similar` map one curve or surface by a `Similarity`; the surface
  comes with the `Sense` of its normal against the mapped parameterisation's (`Reversed` when the
  uv map turns orientation, so a STEP `SURFACE_REPLICA` face flips its sense).
- Enlarging re-traces every intersection edge and any edge drifting beyond `INTERSECTION_TOLERANCE`
  from its faces (`IntersectionCurve::through`, ends pinned to the vertices) and refits its
  pcurves; other pcurves are refined back to `PCURVE_TOLERANCE`. A vertex beyond `MAX_SIZE` or a
  shrunk edge shorter than the resolution is refused.

## Validation

- `Solid::validate` checks a closed, oriented 2-manifold whose geometry agrees with its topology
  and returns the first `ValidationError` with ids. Non-obvious checks:
  - Euler–Poincaré per shell, each fan of faces at a vertex counting as one vertex, so a pinched
    shell has the characteristic of the surface it pinches;
  - an edge used twice by one face only as a seam, its two pcurves apart in the domain: farther
    apart on the surface than `SEAM_SEPARATION`, or half a period or more apart in uv, so a seam
    piece ending at a cone's apex is not taken for a slit;
  - positive volume per lump, each void inside exactly one lump, lumps neither overlapping,
    nesting nor coinciding.
- Volume checks mesh coarsely, sized by the box of edges and vertices (never the classifier-based
  `bounding_box`), retrying finer (`VALIDATION_COARSENESS`) before reporting a void outside its
  lump, an empty shell (a thin lens is empty on a coarse mesh) or lumps that overlap or coincide.
- A shell's sign (lump or void) is its mesh's volume, except that a shell whose mesh is flat (volume
  at most `FLAT_SHELL_VOLUME` of its area times its size) takes the exact integral over its faces
  (`measure::faces_volume`), when that is more than `EMPTY_SHELL_VOLUME` of the same: a cap of a
  torus 0.08 across and 3e-4 high, left standing proud of a prism, has no mesh point inside its
  boundary at any retry, so both its faces mesh alike and the sign was rounding noise
  (`VoidOutside`). On the finest retry a shell whose mesh's volume is within the mesh's chord
  tolerance times its area takes the exact integral the same way, since no mesh that coarse can
  tell its sign: the lens a sphere lying along a torus's inner equator 1.3e-5 off its axis has in
  common with it, 7.2e-7 in volume and 0.23 in area, meshed to a negative volume at every retry
  (-7e-5 at its default tolerance) and was refused as `VoidOutside`. `void_shells`
  and `shell_spans` read the sign as the first retry does.
- Lumps (`topology/lumps.rs`) are checked by probes exactly on each shell: the material depth of the
  other shells (outward +1, voids −1, by mesh parity) must be 0 on a lump and 1 on a void. A probe
  within `DEVIATION_ALLOWANCE` times another shell's mesh deviation is touching and decides
  nothing, so lumps touching at a point, line or face validate; an overlap shallower than that band
  or narrower than the probe spacing is not seen. Nearest triangle and ray parity come from a box
  tree (`TriangleIndex`, boxes widened to every triangle a ray may cross or graze) so up to
  `MAX_PROBES` probes stay cheap on fine retries; each probe polls the interrupt.
- Validation never intersects faces with each other, since every build runs it; `find_crossing`
  does, for importers.
- `Solid::lumps` (`lumps::apart`) takes a solid apart into one solid per outward shell, each void
  going with the smallest outward shell holding it: that shell's `bounding_box` (never the
  `outline_box`, a sphere's flat seam) encloses the void's, and the first point along the void's
  edges and at its vertices that the shell's classifier decides is inside. A void no outward shell
  holds is refused (`VoidOutside`), never handed to some lump, and every lump is validated before it
  is returned; a solid of one shell is its own lump. The document makes a body of each separate
  piece through it. `Solid::joined` is the reverse, appending solids' arenas into one solid of their
  shells and validating it, so lumps that overlap are refused.
- What a builder vouches for (`validate::Vouched`) skips the checks it already passed in a valid
  solid; nothing else is skipped:
  - a coedge marked settled (`SolidBuilder::settle`, from `PlanPcurve::Settled`) was carried
    unchanged (edge curve, interval, face surface, pcurve), so its geometry check against the edge
    is skipped;
  - a loop marked carried (`SolidBuilder::vouch_loop`, from `Provenance::carried_loops`) is a whole
    loop of the valid solid's same face, every coedge settled and in the same order, so its
    continuity and winding are not checked again, nor an inner loop's place when its outer loop is
    carried too;
  - a face marked as keeping its side (`SolidBuilder::keeps_side`, from `Provenance::keeps_side`)
    has the surface and sense of a face of a valid solid and material behind it as there. A solid of
    one shell holding such a face skips the volume check: its shell is consistently oriented
    (`EdgeSenses`), so every normal points away from the material as that face's does, and a
    bounded solid of one shell has its material on the shell's bounded side, so the volume is
    positive. With two shells or more the sign tells a lump from a void and the lumps are placed,
    so the mesh is made whole. The faces with a loop not carried (new faces and faces given a
    new loop) are still triangulated at the first validation tolerance of the whole solid
    (`keeping_loops`), a failure the same `Tessellation` error the volume mesh gave, so a body that
    `display_mesh` could not show even at `COARSE` is refused; only faces whose every
    loop is carried skip it.
  - a plane given a new loop beside carried ones is triangulated with only its outer loop, its new
    loops and the carried inner loops whose edge boxes come within `NEIGHBOUR_REACH` (a hundred
    resolutions) of a new loop's edge box (`new_loops_neighbourhood`); a face of any other surface,
    or with no carried loop, is triangulated whole. On a plane a boundary point is the projection of
    a point of its edge's curve (or its pcurve's end, within the resolution of the curve), so the
    sampled polyline of a loop, refined or parted, lies within the resolution of its edges' boxes,
    and a crossing, a touch or a shared parameter position of two loops needs their boxes to meet;
    carried loops were triangulated together in the valid solid, so loops the new ones do not reach
    cannot fail the face. The outer loop is kept for the face's domain box, which sizes its grid.
    `new_loops_tests.rs` compares the verdict with the whole face's on crossings, touches,
    nestings, tangency to the outer boundary, a new outer loop and random loops, refused and
    accepted.

## `Solid::find_crossing` (for importers)

- Returns a `CrossingCheck`: `Clear`, `Crossing`, or `Inconclusive` naming the first face pair it
  could not decide when no crossing was found (a failed pair is never skipped); STEP import keeps
  an inconclusive solid with a note naming the face entities.
- Edges of one face are intersected with each other; face pairs with overlapping boxes
  (`box_tree.rs`) are intersected, a branch point strictly inside both faces being a `Crossing`
  (neighbours share the known branch, so their other edges are tested against the other face).
- Past `PAIRS_PER_THREAD` pairs a thread, pairs are probed in parallel (`probed`, scoped threads
  with the caller's interrupt), each worker taking the next pair in order and none taking one beyond
  the first crossing found so far, so the answer is the sequential one: first crossing in pair
  order, else the first inconclusive pair. A lead screw's thread is the case it serves.
- Two spline faces whose span patches are apart are `Clear` without intersecting them
  (`BSplineSurface::patches_apart`): every span meeting one face's uv box is held against the
  other's spans meeting its own, each pair apart by more than the resolution in their boxes or in
  either one's slab, else both halved (de Casteljau, the larger patch along its longer side) down
  to `MAX_SPLITS` deep and within `MAX_APART_TESTS` tests in all, past which the faces are
  intersected. Only a span net (`SpanIndex`) has patches, and a uv box reaching past
  the domain (a seam) keeps every span. The VZ330's lead screw has its two helical flanks, 2516
  spans each, never more than half a millimetre apart: intersecting them took 30 s, proving
  them apart 14 ms.

## Faceted solids (`faceted/`)

- `faceted_solids` turns a triangle mesh into one solid per closed shell. It welds vertices within
  a billionth of the diagonal or `LINEAR_RESOLUTION`, whichever is larger, looking in the
  neighbouring cells too (a corner's copies a hair apart across a cell border would otherwise
  survive as an edge too short to build), drops degenerate and repeated triangles, closes holes of up
  to `MAX_FILLED_HOLE_EDGES` edges by a fan, orients triangles and shells consistently, and leaves
  out open, self-folding and empty shells and a shell inside out within a larger one (a sealed
  hollow), counting each in `MeshRepairs`. A corner past `MAX_SIZE` is `FacetedError::TooFar`,
  since the weld's cells would no longer tell points apart.
- A mesh that weld leaves with no closed shell is welded again along its edges only (`Welding`):
  edges no longer than the weld's reach that two triangles share collapse, shortest first, onto
  their lower-numbered end while the ends' only common neighbours are the two triangles' third
  corners and those do not also span a triangle with each end (the link condition, so a
  tetrahedron never flattens), and a vertex every edge of which two triangles share is never
  welded by distance. A shared mesh of a spline face near its pole, rows of points a fraction of
  the resolution apart, otherwise welds into edges three triangles use
  (`a_shared_mesh_whose_sliver_welding_would_pinch_is_welded_only_along_its_edges`). The first
  weld stays first, so every mesh it closed builds unchanged.
- Edge-joined triangles with agreeing normals and corners within coordinate-magnitude noise of the
  first one's plane become one planar face; each shared corner moves to the least-squares point on
  the fitted planes, so every edge lies within `LINEAR_RESOLUTION` of its faces. A face whose
  corners cannot be placed, whose boundary pinches or has no single outer loop is split back into
  triangles; after `MERGE_ATTEMPTS`, or when the build fails, the shell keeps all its triangles. A
  corner on a straight edge between two such faces is left out, so a box imports with 12 edges.
  More than `MAX_FACETED_FACES` faces in all is refused. `FacetedSolids::sources` lists, per solid
  and face, the input triangles it was made of (hole-closing fans have none).
- A corner is snapped by solving for its move from where it lies, not for its position, since the
  weighted system is nearly singular for a corner on one plane alone (a cap's fan centre) and
  Cramer's rule lost a ten-thousandth of the coordinates to cancellation, so a slanted rod's caps
  never joined (`a_rod_lying_on_a_slant_becomes_one_round_face_between_two_flat_caps`).
- `FaceFitting::Rounds` (mesh import; the STEP reader's facet fallback takes `Flat`) also
  rebuilds cylinders, cones, tori and spheres (`faceted/round.rs`, least squares in
  `round_fit.rs`, meeting circles in `meridian.rs`). A `RoundFit` is an axis, a radius at its
  origin and a slope (zero for a cylinder), or for a torus or sphere a tube radius about the
  circle of that radius (zero for a sphere) in the plane through its origin. The tolerance
  (`FacetedSolids::fit_tolerance`) is a thousandth of the median edge length, at most 0.05 mm and
  at least the coordinate noise. Tori are grown first from every planar region, then spheres, then
  cylinders, then cones, each from the regions left: any single row of facets round a surface of
  revolution has its corners on two circles, so it fits a cylinder or cone exactly and a sphere
  too, and a narrow strip from a sphere's pole fits a cylinder within the tolerance; a doubly
  curved face has to claim its rows first. Edge-joined regions turning at most 30.5° from the one
  they join are grown while every corner stays within the tolerance of one surface and every
  normal within 5° of the angle the surface's normals make with its axis (square for a cylinder,
  of the surface's own normal for a torus or sphere). A cylinder's axis comes first from the
  normals (the direction they spread least along), then a five-parameter Gauss-Newton fit,
  refitted per candidate up to 16 regions and then on each quarter's growth. A cone's axis is the
  normal of the plane through its normals' tips (they all make one angle with it), its centre from
  an algebraic fit with the radius squared quadratic in height and its radius and slope from a
  line through radius against height, then a six-parameter fit; a cone takes the smoothest turn
  first while its fit is undetermined, stays undetermined through up to 8 regions while no sane
  fit holds, refits before refusing a candidate and offers its refused candidates once more each
  time it has grown, since its fit over a narrow arc is far less certain than a cylinder's. A
  region spanning under 60° round its axis stays faceted, and a 30° turn limit keeps octagons and
  cubes flat (for a cone, measured round its axis, since its facets' normals turn less than their
  sides). A cone must change radius by more than the tolerance, its normals lie at least 10° off
  its axis (a near-plane fit of a few noisy facets is no cone), and no corner lie past its apex.
- A torus or sphere is only tried on at least 4 regions whose normals are doubly curved: their
  tips lie at least four thousandths off the one circle best through them, which any band of
  facets round a surface of revolution meets (its normals all make one angle with the axis). It
  is tried every second region while undetermined (up to 8, grown breadth first), with the cone's
  patience while under 64 regions, and the point list is copied only for a refit. A torus axis is
  tried from the two largest joined planes beside it and from the line meeting every facet normal
  line (the smallest eigenvector of their Plücker condition, by inverse iteration); given an axis,
  the centre is the point the projected normal lines pass nearest, the tube an algebraic circle
  through radius against height, then a seven-parameter fit. A torus whose ring radius is within
  the tolerance or whose corners a sphere holds (refined from its centre or from the normal lines)
  is no torus, and a torus growth reaching a patch a sphere holds is abandoned, so the sphere pass
  takes it; a spindle torus keeps to its outer side. A sphere's centre is the point nearest its
  facet normal lines, then a four-parameter fit; its axis comes from its boundary loops, each a
  flat circle whose plane's normal passes within twice the tolerance of the centre, all parallel
  (a whole ball, with none, takes Z). A facet's normal may stray from the surface's at its
  centroid by 5° plus the tilt its corners allow (the sagitta across its longest span over its
  height, so the slivers of a tessellated pole pass), and no facet spans more than 30.5° round
  the axis unless it surrounds it, nor more than 30.5° round the tube (else a fillet's long first
  strip and a corner's pole slivers fit a torus together). A torus or sphere needs at least 12
  regions; the regions of a growth that ends without one are not seeds again for that kind, and a
  torus growth that turns out spherical spends every region the sphere holds, flooded from its
  members, so a filleted box's eight corners are not each reseeded from every facet. A sphere
  whose boundary loops give no axis (a corner where three fillets meet) is partial and takes any
  axis square to the mean direction from its centre to its points.
- A round is built when its boundary is two whole rims (a ring), for a whole sphere one rim
  closing at a pole on its axis (a cap) or none (a ball), or one loop of chains each shared with
  one neighbour, every chain starting at a corner that the round, that neighbour and the one
  before touch, every other vertex touched by the round and that neighbour alone (a patch, a
  round stopping short of a full turn). A patch alternates rims and lines, at least four chains
  winding zero times round its axis. A rim is a plane square to the axis or a round about an axis
  within 5° of its own (joined); a line is a plane along the axis whose shared vertices lie on one
  meridian (for a cone any plane through a ruling) or a link. A link ties a cylinder or cone to a
  partial sphere (a rim on the cylinder or cone, the sphere's centre on its axis) or to a torus
  whose axis is within 5° of square to its own (a line on the torus, its tube's meridian arc, and
  a rim on the cylinder at the height of the torus axis): a fillet round a rounded corner running
  into the straight fillets beside it. A partial sphere's one loop (`Boundary::Circles`) may meet
  only joined planes and linked cylinders or cones. A round whose joined or linked round is not
  itself classified is dropped with it, until nothing changes. Before classifying, `untangled`
  moves the triangles that growth gave the wrong side of a link: the plane square to the
  cylinder or cone axis through the sphere's centre, or through where it crosses the torus axis,
  parts the two, and a triangle on the other's side whose corners the other round holds goes to
  it, splitting the planar region it was in; the graph is then rebuilt.
- Then the rim planes of rounds sharing one, or joined across a rim, get one direction (an
  area-weighted mean; the rounds' axes when the group has no rim plane, a capsule), and planes
  along an axis are turned square to it. A lone cylinder with neither rim nor joined round (a
  box's edge fillet, bounded by two side planes and two links) waits for the other groups and
  takes the direction two of its line planes cross along. Rounds tied by links share one radius
  (`held_radii`, the mean of each cylinder's radius and each torus's or sphere's tube weighted by
  points), held as an equality in their fits, so a corner sphere and the fillets round it meet on
  whole circles. A plane within the tolerance of tangent fixes the circle (the fit constrained by
  tangent planes already fixed, and the held radius) or is moved onto it, each refused if a corner
  would leave the tolerance. A lone cylinder is settled as a circle in that direction; other
  rounds joined across rims share one axis line, fitted together (one centre, a radius per
  cylinder, a radius and slope per cone, a height and radius per sphere, a ring radius, height and
  tube per torus, with held radii and tangent line planes of cylinders as constraint rows), and
  stand or fall together. A partial sphere is then centred on the point nearest its linked rounds'
  axes, refused when any misses it by more than a tenth of `LINEAR_RESOLUTION`. A cone's ruling
  plane is turned through its apex (both apexes when two cones share it) and onto the tangent
  plane touching its cone, a torus's meridian plane is moved onto the torus axis, each refused
  with its rounds if a corner would leave the tolerance. A torus within twice the tolerance of
  tangent to a rim plane, or a torus or sphere to a cylinder or cone across a rim, after that fit,
  is fitted again with each such tangency an equality (Lagrange multipliers), so a fillet meets
  its neighbours exactly. Where two coaxial rounds meet in the meridian half-plane
  (`meridian::meet`), lines meet where their radii agree, and an arc meets a line, a level or
  another arc at the crossing nearest the rim's corners, or at the foot of its centre when it
  misses by under a tenth of `LINEAR_RESOLUTION` (a tangency fitted exactly); refused if a corner
  on it lies more than twice the tolerance away. Sets tied by links stand or fall together.
- A ring gets a seam at its lowest vertex, or at a vertex a round joined to it has already
  placed, carried to the nearest unplaced vertex of the other rim (along a ruling, or for a torus
  or sphere along the meridian arc of its tube that covers the face's corners), so a shared rim
  keeps one vertex when both seams meet it; a cap's seam runs from a rim vertex to a pole vertex
  and a ball's from pole to pole, each used twice by its face as `revolve` does. A patch is framed
  from the middle of its span so it never crosses the frame's seam. Its corners lie on the rim's
  circle at the angle round the axis where the line meets it: where the line plane cuts the
  circle (for a cone where its tangent plane touches), or for a link where the other round's axis
  crosses. A partial sphere's corners lie where the circles of its two neighbours meet on it (a
  plane's section, a linked round's rim). `plane_meeting` and `meeting_circle` give the edges: a
  sphere meets any plane in its section and a linked round on that round's rim; a plane through a
  cone's apex meets it in a ruling line, otherwise a plane whose normal lies within 60° of a
  cylinder's or cone's axis meets it in a circle and any other in a line; a torus meets its meridian plane in a tube arc and a linked
  cylinder or cone on the rim through where their axes cross. A circle edge is framed from the
  round's own frame when it lies square to the axis, otherwise from its first vertex. A round
  whose region fails assembly or validation (blamed faces and their round neighbours, every
  round when no blame reaches one) is left faceted and the shell rebuilt, counted in
  `unbuilt_rounds` with those grown but not built; `cylinders`, `cones`, `spheres` and `tori`
  count those built.

## Measuring (`measure/`)

- `distance` returns a `Separation` (closest points and an `Accuracy`): `Exact` only when every
  step was closed form, `Approximate` as soon as seeding and alternating projection found it.
  `angle` of straight edges sharing an end is the angle inside the corner (0 to 180°), otherwise
  the acute angle between the lines or planes.
- Besides points, edges and faces of a solid, an `Element` is a free `Curve` over an interval
  (sketch geometry, measured like an edge; `curve_measure` gives its length and circle form), an
  unbounded `Axis` or an unbounded `Plane`. Axis–axis, axis–plane and plane–plane are closed form.
  Against anything bounded, an axis is the segment over the projection of the other element's
  bounds, and a plane is a face that contains every point and has no edges, kept second in a face
  pair so the bounded face seeds the search.
- `mass_properties` (`measure/mass.rs`) integrates area, volume and first and second moments
  exactly over each trimmed face: the divergence theorem gives a surface integral, and Green's
  theorem in the face's uv domain a line integral along its coedges of a strip integral across one
  parameter from the middle of its range (`∮ H dv` for strips across u, `−∮ G du` across v, so
  edges along the strip's parameter contribute nothing). Each face strips across whichever
  parameter costs less by an estimate (`strip_parameter`: each coedge that moves in the other
  parameter, its curve's pieces times a strip's evaluations), never across v on a surface with
  poles, whose loops close along the pole line without a coedge. A thread's flanks (16 rational
  spans a turn along the helix, one across the ruling) and a turned-down shaft's crest band (u
  unwrapped over 28 turns) strip across v, and a fitted pipe (four rational quarters round, 512
  cubic spans a turn along the path) across its path, the section edges being its only coedges
  moving round it. A coedge on an exact curve whose pcurve keeps the other parameter within
  `LEVEL_SLACK` (1e-10 of its range) is skipped, contributing nothing, since projection noise
  would otherwise spend a strip at each of its points; an intersection curve is never skipped,
  its marched points lying about 1e-8 off the isoline its pcurve follows (a flank's crest edge,
  whose area moves 3e-8 if it is). Each boundary point is the edge's exact point projected onto
  the surface with the pcurve as hint, its rate the derivative of that projection (`along_rate`:
  the Jacobian's normal equations less the edge's offset from the surface against the second
  derivatives), so the integral follows the projected path itself rather than the tangent mapped
  onto it; with the tangent alone an intersection curve 1e-8 off its faces moved a torus face's
  volume 1.2e-6 in 286 between the two directions. Each loop is closed in uv: the step from one
  coedge's projected end to the next one's start (about 1e-10 on a torus cut by its shifted copy)
  adds the strip at its middle times the step (`gap_integral`), unless wider than `GAP_LIMIT` of
  the domain (a period across a seam). With both, that face measures the same either way within
  5e-11 of its volume, so neighbours may strip in different directions. The boundary integral is
  adaptive Gauss–Kronrod (`quadrature.rs`, 15 points, bisecting until the 7-point error is within a
  relative tolerance of its own magnitude or an absolute floor scaled to the body), and so is a
  strip across a direction where the surface is not polynomial. Along an intersection curve the
  boundary takes the 7-point pair instead (`KRONROD_7`, Kronrod's extension of 3-point Gauss, the
  same tests on its 3-point error): each marched piece is a short Hermite cubic, on which the
  3-point error already meets the tolerance, so a piece settles at 7 evaluations, and a strip at
  each, instead of 15. On the M4×20 shaft every crest-edge piece settles at once and its volume is
  unchanged to the last digit; the lenses of a sphere in a torus's inner equator
  (`boolean/tests.rs`) come out at most 2e-14 mm³ from the 15-point ones, inside the boundary
  floor, in about half the evaluations. Either integral is broken at quarter turns,
  curve and surface knots and where a boundary crosses a knot line, so each piece is smooth. A
  boundary running along a knot line within `KINK_SLACK` (a pipe's seam on its periodic knot)
  crosses nothing, and breaks within `SLIVER` (1e-9 of the range) of an end or of each other merge,
  so no piece is a rounding-sized sliver bisected to depth 30. A strip across a rational spline
  halves each span first (the 7-point estimate on a rational quarter circle is 2e-11 off). Across a
  polynomial direction a strip takes a fixed rule per piece instead (`StripKind`): with the point of
  degree p and the normal of degree q along it (`degrees_across`: a spline direction whose weights
  do not vary along it is p and 2p − 1, an extrusion's u on a line or non-rational spline profile p
  and p − 1, a revolution's v on one p and 2p − 1), every moment is a polynomial of degree at most
  3p + q (the second moments' x x (x · n)), so Gauss–Legendre with (3p + q)/2 + 1 points
  (`gauss_legendre`, Newton on the Legendre recurrence) is exact on each piece between knots, 8
  points across a cubic instead of 15 or more. The area's density, the root of a polynomial, takes
  the same points while the normal's length varies by at most `AREA_SPREAD` (5%) over them, which
  keeps it within 5e-15 even when that variation is a complex zero of the squared normal close to
  the piece (the pipes' areas are within 1e-13 of a tensor rule on half spans, and no piece of
  theirs varies more); a piece that varies more, its normal nearly vanishing inside it or the
  surface bending, takes the adaptive 15-point rule for its area alone, the moments staying on the
  exact rule. Without it a cubic patch whose normal nearly vanishes inside its span read its area
  1e-3 off (`mass_tests.rs`, within 1e-10 with it). A rule of 15 points or more stays adaptive.
  Across a ruling (p and q at most 1: a plane, a cylinder's, cone's or extrusion's v, a thread
  flank's degree-one v) one evaluation at the middle of the piece gives the point and the normal
  along the whole ruling, the point moving by the ruling's derivative and the normal turning by the
  ruling crossed with the mixed derivative, so the moments are three-point Gauss (`QUARTIC_RULE`,
  exact to degree 5) on those lines and the area the closed form of a quadratic's root
  (`mean_length`, split into the normal's part along its change and the height square to it, so it
  neither cancels when the normal barely turns nor divides by zero where the normal passes through
  it). Values are about the centre of the box of edges, which keeps second moments from cancelling.
  A face that does not converge within `FACE_EVALUATIONS`, or meets a non-finite value, takes its
  mesh triangles instead and is listed in `SolidMass::meshed_faces`. The boundary integrand (a strip
  integral times the rate of the projected edge point) carries noise of about 1e-11 of its largest
  value, however small it is where the boundary turns, so a piece is also accepted when its error is
  within `BOUNDARY_NOISE` (1e-10) of the largest density seen so far times its length
  (`Tolerance::noise`; strips have none). Without it a thin sphere lens (a sphere 1.6e-4 off centre
  in a torus's inner equator) bisected to depth 30 at every such turn, spent the budget and went to
  the mesh, which read its mass 8e-3 off in 474. Every piece, strips included, also accepts an error
  within `PARAMETER_ROUNDING` (8 ulps) of its middle parameter times the spread of its samples, the
  noise of evaluating at parameters rounded to f64: an intersection edge 25 long whose ends turn
  round within 4e-6 (the lens of a sphere 1.3e-5 off a torus's inner equator) changes its density
  over less than 1e-9 of its parameter there, and those pieces bisected to the parameter's last
  bit, spent the budget and left the lens to its mesh. Every evaluation is counted in the `tally`:
  `measure/swept_tests.rs` holds a 1 mm round pipe along three helix turns to 800 thousand (about
  751), along three turns of a flat spiral to 1.6 million (1.5) and a threaded M4×20 shaft to 350
  thousand (317), none meshed, the pipes' volumes within 1e-6 of their analytic ones (the path's own
  approximation) and their volumes and areas within 1e-10 of a tensor Gauss rule over their faces'
  knot cells, the shaft within 1e-6 of the analytic groove. `mass_properties_tessellating` takes a
  sampling tolerance and tessellates only when some face does not converge (failure is
  `MeasureError::Meshing`). `face_area` is the same integral for one face (`None` when it gives up).
- `extent` is the tight box, not a bound like `Solid::bounding_box`: vertices, conic edges'
  closed-form extremes, spline and intersection edges' critical points along each axis, sphere and
  torus extremes inside their faces, and for revolution and spline faces whose hull reaches past
  that box, a monotone Newton ascent from the grid's local peaks along each axis, kept when inside
  the face.
