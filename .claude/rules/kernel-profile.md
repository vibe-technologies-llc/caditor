---
paths:
  - "crates/caditor-kernel/src/profile/**"
  - "crates/caditor-kernel/src/build/**"
---

# Profiles (`profile/`)

- `Profile::new` takes `ProfileCurve`s (line, circle, CCW arc, clamped B-spline, rational with
  weights via `ProfileCurve::rational_spline` for sketch conics, ellipse or CCW elliptical arc as
  centre, major axis vector and minor radius; `Curve2::Ellipse` runs by its angle parameter), each
  tagged with the sketch entity id as a plain u64, and builds the planar arrangement. Tolerance is
  `RELATIVE_TOLERANCE` of the profile size, at least `LINEAR_RESOLUTION`.
- The document converts a solved sketch to `ProfileCurve`s, keeps the chosen `RegionReference`s in
  the feature, resolves them and calls `extrude`/`revolve` with the feature id
  (`kernel-operations.md`).

## Arrangement

- Spline intersections (self-crossings included) are subdivision plus damped Newton; pairs are
  pruned by box before any budget is spent; running out is `TooIntricate`. Ellipses take the same
  path.
- Overlapping collinear or co-circular pieces merge (lowest entity id kept); dangling pieces and
  bridges are pruned. If pruning or merging removed anything, the arrangement is rebuilt without
  the cuts where only the cut curve survives (a stray line touching an outline, a bridge's foot)
  and without the curves every piece of which merged into another's (a body edge on a sketch
  circle, whole or in arcs), which would otherwise come back whole beside the curve kept and bound
  a region of their own; cutter sets list only curves with pieces surviving at the vertex, so
  stray geometry never adds or renames a vertex. A cut is kept where the cut curve's pieces merged
  into another's: a whole edge line lying along a shorter one keeps its cut where a line ends on
  the shorter, else its piece spans the cut unmerged beside the shorter's two, and the region
  beside them would be lost.
- A failure that does not know its culprits is rebuilt from fewer curves (`culprits.rs`, within
  `PROBE_BUDGET` attempts) until the failing set is small enough to name (`NAMED_AT_MOST`).
- Errors name entity ids. `NoClosedProfile` carries `OpenEnd`s (curve, point, nearest end of
  another curve, gap), capped at `MAX_REPORTED_OPEN_ENDS`.

## Regions

- A `Region` has a CCW outer `ProfileLoop` and CW holes of `Piece`s (entity, 2D curve, parameter
  range, reversed), the region on the left of every piece.
- A `PieceId` is the entity plus what bounds each end (`PieceBound`): its own start or end, or the
  sorted ids of the curves cutting it there with an occurrence counted along the curve (`Cut`). A
  circle has no start, so a cutter set meeting it more than once gives `Crossing` bounds (a tag of
  its own, so no older name means another arc), ranked by the side each cutter heads to across the
  circle, then position along the lowest-id open cutter, and only last the circle's own angle, so
  moving a crossing past the parameter origin never swaps its arcs' names.
- A `RegionKey` digests the set of (entity, side) pairs of the boundary; regions sharing one are
  told apart by piece ids. Whether a key is tie-broken is decided once over the whole arrangement,
  so a region keeps its key whatever else is selected with it.
- A cycle is a face only when its area exceeds tolerance² and its mean width (twice area over
  perimeter) exceeds `SLIVER_TOLERANCES` tolerances; thinner ones are no region and no outer
  boundary.
- Depth counts nesting: a face lies one deeper than the single face its whole boundary borders (a
  hole touching its outline, a circle tangent inside another), else than the face its connected
  component lies in, so a grid's cells keep their outline's depth.
- `select` with `Selection::EvenDepth` (default) or explicit keys returns the union of the chosen
  regions as new regions keyed the same way, so adjacent regions sweep as one lump. A hole goes to
  its lump's outer loop through faces joined across pieces chosen on both sides (linear in loops);
  a probe point's containment decides only when a lump has several outer loops or none.
- A union's loops join consecutive pieces of one curve (`joined.rs`): same entity and direction,
  a line running on or the same curve continuing in parameter, at a joint no other piece of the
  region starts from. The joined piece keeps the first's start bound and the last's end bound, and a
  loop left one whole circle or ellipse is named and ranged as an uncut one, so a disc crossed by
  diameters and chosen whole sweeps one side face, not one per sector. Keys are computed before
  joining, so they stay those of the arrangement.
- `Region::triangulate` samples each loop into a polygon in which a piece gives every sample but
  its last, the joint being the next piece's start, so two pieces meeting at a crossing share one
  point however far apart rounding left their ends. Polygon points within `WELD_TOLERANCES`
  arrangement tolerances of one another, across loops too, are one vertex of the triangulation
  (`Welded`), and a boundary segment crossing another is split there rather than refused. A
  circle tangent to a line within solver noise meets it at two crossings a micrometre apart, the
  ends of the pieces between them further apart than `LINEAR_RESOLUTION`; unwelded, the loops
  crossed themselves and the region got no mesh or triangles outside it, drawn as a wedge of
  missing fill beside the tangent point.
- `triangulate_rings` is the same constrained Delaunay over polygons given as points, for callers
  that must map every triangle corner back to an input point (the STEP reader closing over a lost
  face with holes): no welding and no splitting, so it refuses (`None`) rings that share a point,
  cross, overlap or pass through another's point, or have fewer than three points. Triangles are
  counter-clockwise, indexed into the rings' points taken in order, filled by the same parity
  (`rings_triangulate_with_their_holes_cut_out_and_refuse_when_they_cross`).
- `section_of` (and `Region::section`) gives area, perimeter, centroid and second moments about
  the centroid along the sketch axes (`AreaMoments`: Ix = ∫y², Iy = ∫x², Ixy, polar) with
  `PrincipalMoments` (no angle when the two agree within `ISOTROPIC_SHARE`). Green's theorem as
  signed fans from a reference point at the bounds' centre (far-off sketches keep their digits):
  lines and arcs in closed form, splines and ellipses by adaptive Gauss-Legendre against
  `QUADRATURE_TOLERANCE` of the size, making the section `Accuracy::Approximate`. Regions of a
  profile are disjoint so integrals add; a piece met on both sides is interior and adds no
  perimeter.
- A `RegionReference` keeps what a feature chose: the key, the boundary pieces and an anchor (the
  centroid of the largest triangle of `Region::triangulate`, `RegionMesh::anchor`). `resolve` gives
  `Same` when the key still exists, else `Healed` to the region most like it among those sharing at
  least one (entity, side): holding the anchor, then most pieces shared, then most pairs shared,
  breaking a remaining tie by distance from the anchor to each tied region's bounds and bounds
  centre when one is held; an unbroken tie is `AmbiguousRegion`, nothing shared is `Gone` (a hole
  drawn inside a chosen region keeps the region around it, a splitting line keeps the part holding
  the anchor, a disc whose circle was deleted is gone rather than taken for the region it was a
  hole of). A key-only reference (one without boundary pieces) is `Same` or `Gone`.
  `resolve_regions` resolves a feature's whole choice and fails only on a tie or when every chosen
  region is gone (`MissingRegion`).

## Pieces cut by other edges (`cut.rs`)

- `CutProfile::new(plain, curves, cutters)` divides a sketch's regions by further curves (the
  document's body edges, `document.md`) without making them sketch curves. Only cutters whose box
  meets the plain regions' bounds (expanded by the tolerance) take part: one entirely outside cannot
  bound a region inside, and leaving it out keeps a far outline of hundreds of edges out of the
  arrangement. Cutters carry ids above every sketch entity, so a sketch curve lying along one is the
  one kept, and a cutter lying wholly along sketch curves cuts nothing.
- The arrangement of curves and cutters is an ordinary `Profile`: its regions are keyed and named as
  any other, a cutter's pieces by the cutter's id, so a piece keeps its name while the cutter keeps
  its id. `offered` gives the regions lying inside a region of the plain profile with that region's
  key (the holder: the plain region holding a probe point stepped `PROBE_STEPS` tolerances to the
  region's side of one of its first `PROBED_PIECES` pieces, checked inside the region); faces
  outside every sketch curve (the rest of a face, a window outside a circle) are never offered.
  `is_cut` says whether any offered region is bounded by a cutter; without one the pieces are the
  plain regions.

## Offsets and walls (`strand.rs`, `wall.rs`)

- A `Strand` is a line or an arc (signed sweep, a full circle a whole turn) in the direction of
  travel. `offset_strands` moves every strand of a chain or loop to its left by a distance and
  re-meets each corner: tangent corners at the moved ends' midpoint, others at the crossing of the
  moved carriers nearest an aim (the previous level's corner when tapering), failing as
  `OffsetFailure` (`Shrinks`, `Apart`, `Folds`). `polygons_cross` finds proper crossings between
  non-adjacent segments of sampled loops.
- `wall_regions(curves, thickness, WallSide)` chains curves by their ends (within the
  arrangement's relative tolerance; three ends at a point are `Branches`), offsets each chain to
  both sides (`Inside` is the side a closed chain encloses, or an open chain bends around by the
  sign of its area closed by its chord; `Centred` half each way) and returns one region per chain:
  an open chain's outline closed by straight caps, a closed chain's ring. Pieces keep their entity
  with bounds no arrangement makes, so faces are named stably whichever way the chain is drawn:
  the entity's right side `(Start, End)`, left `(End, Start)`, cap at its start `(Start, Start)`
  and end `(End, End)`. Too thick a wall, corners that no longer meet, a turned-over loop or walls
  crossing each other (`CrossesItself`) are refused. The regions extrude, revolve and taper like any
  other, splines and ellipses included.
- A chain holding a spline, ellipse or elliptical arc offsets through `Course` (`course.rs`): a
  `Strand` or a `Bent` curve (its source, a signed offset and its reach, exact: a point moved along
  the curve's left normal, continued straight along the end tangent beyond fractions 0 and 1), and
  a `Trimmed` one once cut (its two `Cut`s: a fraction, which runs past 0 or 1 by the length of
  the tangent ray used, and the point). A chain of strands alone goes through `offset_strands`
  unchanged. A bent curve whose offset would pass `STRETCH_FLOOR` of its length or fold back
  (`1 - offset * curvature`) is `Shrinks`. Joints: tangent ones need no trimming; a sharp one
  between a curve and a strand is the root of the offset curve's signed distance to the strand's
  moved carrier nearest the corner (the aim), or the end tangent's ray meeting that carrier
  (`bent_meeting`); between two curves it is the crossing of their offsets found by Newton from
  the segment crossings of their sampled offsets, or of the two end tangent rays
  (`bent_crossing`), nearest the aim; none is `Apart`. `Course::curve` turns a course into a
  cubic interpolating spline through exact offset points: nodes (`graded`, `grading.rs`) start
  uniform over the cut's fractions with the junctions 0 and 1 among them and halve every interval
  whose midpoint strays from the exact offset by more than `FIT_TOLERANCE` of the curve's reach
  (at most `FIT_CEILING`), so the curvature jump where a ray meets the curve is graded in and
  the spline is within a tenth of a micrometre of the face it bounds; a side at zero offset keeps
  the original curve. Cutting is lazy (a `Trimmed` fits only when its curve is asked for), which
  keeps the joint samples of a taper cheap. A whole ellipse is a closed chain of one curve, its
  ring sides closed fitted splines.
