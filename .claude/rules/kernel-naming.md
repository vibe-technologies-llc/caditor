---
paths:
  - "crates/caditor-kernel/src/naming/**"
  - "crates/caditor-kernel/src/build/**"
  - "crates/caditor-kernel/src/boolean/**"
  - "crates/caditor-kernel/src/blend/**"
  - "crates/caditor-kernel/src/shell/**"
  - "crates/caditor-kernel/src/pattern/**"
  - "crates/caditor-document/**"
  - "crates/caditor-step/src/read/**"
---

# Naming and references

## Names (`naming/`)

- `FaceName`, `EdgeName` and `VertexName` are 128-bit FNV-1a digests over a canonical little-endian
  encoding with a tag byte per constructor. They are stored in files: the encoding, the tags and
  the digests pinned in `naming/tests.rs` never change; later generators get new tags.
- A face is named by its feature and what made it. A pattern copy's index is its step along each
  direction (row 0 for circular and curve patterns), so changing a count never renames kept copies;
  a point pattern's is the sketch point's id plus one, so copies keep names as points come and go.
- A tapered extrusion spanning its sketch plane has two side faces per piece: `side` towards the
  extent's end, `side_behind` the other, so adding a taper keeps the end side's names.
- An edge is `between` an unordered face pair. Shared names are split by `between_at` (adds the end
  vertex names, faces oriented by the edge, fixed order when both ends match so reversing a closed
  edge keeps the name), last by `occurrence`: the index in the order of their midpoints rounded to
  a 1e-4 grid and compared by world x, then y, then z (`occurrence_order`). That order depends on
  placement: turning the sketch plane changes the axis ordering them, and a midpoint within an ulp
  of a cell boundary can round either way after an upstream edit, so two such names can swap. Names
  keep this order, since they are stored and blend faces are named from them; references carry a
  rank that wins over it (below). `seam` names a full revolution's profile seam.
- A vertex is `VertexName::of_faces` the faces around it.
- `FaceOrigin` says what a face came from. A patterned copy is `Copy`: a `FaceCopy` (pattern
  feature, copy index) with the original's feature and `Made` kind; `original()` gives the origin
  copied, `features()` both features. A copy of a copy keeps only the latest pattern.
  `with_features` renames the features an origin names, keeping what made the face; pasting
  compares a copy's faces with the original's by it (`document.md`).
- `Solid::imported(feature)` names faces by position in the stored STEP text (never changes) and
  edges `between` their faces, disambiguated like sweeps.
- Split pieces (`split_faces`, `kernel-operations.md`) are `FaceName::split` of the split feature,
  the original name and the tool side (`SplitPiece`), keeping the original's origin; pieces on one
  side share a name and are told apart by neighbours. A face colour finds its pieces by computing
  these names forward from the split features (`FaceSplits`, `document.md`), since a digest cannot
  be reversed.
- A swept side face is `FaceName::swept` of the feature, the profile piece, the path segment's key
  (the caller's: a sketch entity or an edge name) and its part (1 for the stretch before a closed
  path's opening point, else 0), so a face is named by what made it, never by its place on the path.
  A pipe's bend between two path curves is a path segment keyed `path_bend` of their keys (tag
  `PATH_BEND`), so its faces keep their names when the bend radius or the curves change.
- A lofted side face is `FaceName::lofted` (tag `LOFTED_FACE`, after the edge tags) of the
  feature, the first profile's piece, which part of that piece it is after splitting for matching
  counts (by parameter order) and the leg (the pair of neighbouring profiles a ruled loft joins, 0
  for a smooth one), so changing later profiles never renames a face.
- A thread groove face is `FaceName::thread` of the feature and its part (`kernel-operations.md`),
  a coil face `FaceName::coil` of the feature and its part (tag `COIL_FACE`).
  A closing face of `enclose_faces` is `FaceName::closure` of the feature and the sorted, deduped
  names of its edges.
- A blend repeated on a pattern's copy (`blend_copy`) names its faces as a blend of the pattern's
  id and the copy's edge, with origin `Copy` of the pattern and the blend's feature
  (`kernel-operations.md`). A shell over copies (`shell_copies`) keeps the shell's names and makes
  the inner faces of a copy's faces `Copy` origins of that copy.
- Faces merged by replacing or by levelling a riser (`kernel-operations.md`) take one face's name and
  origin: the replaced one's, the smallest `FaceName` among several, and for levelling the still
  one's. Every edge keeps its name, a joined one its piece's beside that face.
- Boolean fragments of a split face keep its name and origin; pieces keep their edge's name and new
  edges are `between` their two faces, before the plan disambiguates duplicates. A pattern renames
  a copy's faces, then its edges from those faces.

## References (`naming/reference.rs`)

- References keep later features attached to generated topology. Resolution never guesses between
  equals: a tie is `ReferenceError::Ambiguous` with the candidates, no match is `Missing`.
- A `FaceReference` is a face's name, origin and neighbour names. It resolves to the one face of
  that name still sharing a neighbour (or none recorded); among several of that name (split
  fragments), to the best neighbour match; when the name is gone, to the face of the same origin
  sharing a neighbour.
- An `EdgeReference` is an edge's name, its two face names with `FaceOrigin`s (`None` for a face
  that has none) and end vertex names. It resolves by name, else among edges between the same
  faces, told apart by matching ends (an edge sharing no end is never taken). With no edge between
  those faces (a cap renamed because a hole was added) it falls back to edges whose faces each keep
  the name, then the origin; `resolve_by_names_in` skips the fallback.
- An `EdgeReference` to an edge sharing its faces and ends with others also carries a `rank`
  among them (`naming/rank.rs`), and a rank telling one edge apart wins over the name's number.
  The rank orders the group first by the edges' oriented `between_at` names, then within one name
  by position along the chain of edges between the two faces, walked from the end whose vertex name
  is smaller (the pieces of a split edge), or else by the midpoint in the frame of the first face's
  surface (the surface's own frame for planes, cylinders, cones, spheres and tori, one taken from its
  derivatives otherwise), coordinates within `LINEAR_RESOLUTION` being ties. Edges a rank cannot
  tell apart share it and resolve by name as before; a reference without a rank (an older file,
  `EdgeReference::new`) resolves by name exactly as before. A lone edge gets no rank. What remains:
  a fillet face is named from its edge's name, so one feature rounding two edges of one group can
  still swap its faces' names when their order flips; `resolve_named` (lighting) uses names only.
- `EdgeNaming` indexes a solid's edges in one pass; code handling many references builds it once per
  solid and uses `capture_in` and `resolve_in`, or uses `EdgeReference::capture_with_vertices` with
  already-cached vertex names (such as `SolidResult::edge_reference`). When only an exact-name match
  is wanted (such as `viewport::LitRows` lighting referred geometry), `FaceReference::resolve_named`
  and `EdgeReference::resolve_named` resolve against the solid's cached `NameIndex` without building
  `EdgeNaming` or scanning the solid per reference.
- An edge along an extrusion's or revolve's side whose sketch curve was later split by trim, split
  or break is followed onto its pieces (`SplitEdges::follow`, `caditor-document/src/split_edges.rs`,
  used by blends, measured edges, edge middles, stations along an edge and selection sets). The
  split-off piece's side face has a new name, so the reference resolves to the edge on the kept
  curve alone; the pieces are known from provenance, not geometry: the sketch records the curve
  each piece was split from (`Sketch::split_from`, `pieces_of`, `sketch.md`).
  Ends are compared with the face names around each vertex rewritten to the reference's (every
  side face of a piece to the reference's side, the shared cap to its other face), so a renamed cap
  does not hide them. The found edge is widened only at an end that no longer matches: walking
  along its line or circle (`Travel`, by position along the curve) through the pieces' edges on the
  same cap until one carries the missing end. A reference chosen after the split matches at both
  ends and stays on its piece; a second split of it widens only to the pieces of that part. A
  piece no longer on the curve that carries the missing end, or pieces of a curve that cannot be
  ordered, is `Followed::PartlyLost`: the blend fails saying the edge was split and only some
  pieces can be traced, with the fix to choose them again (`BlendUnresolved::PartlyFollowed`). An
  end matched nowhere (changed by something else) keeps the one edge. Healing leaves a
  widened reference as it is (`ReferenceVisitor::followed_edges`, which every user of
  `SplitEdges` goes through), so Update references never narrows it to one piece.
- Each user takes the pieces as what it means by the edge. A selection set's edge is every piece (a
  set is many things already); a partly traced one keeps the pieces traced and reports a
  `SetLoss::Edge`. A measured edge (`Located::Pieces`) reads its length and sweep as the pieces'
  sum, its radius from any of them (one circle), and a distance, offset or angle from the nearest
  piece; partly traced fails asking to measure again. An edge middle and a station along an edge
  need one curve to walk: `SplitEdges::run` chains the pieces end to end into an `EdgeRun`
  (`edge_run.rs`, oriented like the piece the reference resolves to, so distances from the start
  keep their sense) and walks it by arc length. Pieces with a gap between them (`Unrun::Gapped`)
  or partly traced (`Unrun::PartlyTraced`) fail in words asking to choose the piece or edge again,
  never moving to one piece silently.
- A projected edge (`projection.rs`, `document.md`) takes the same `EdgeRun` and projects it as the
  one curve it already is: the run, oriented like the piece the reference resolves to, becomes one
  line, one arc or one elliptical arc from the run's start to its end, or one sampled spline by arc
  length along the run, so the entity, its points and every constraint and dimension on them keep
  their ids and nothing is lost. Gapped or partly traced pieces fail the sketch (`Unjoined`,
  `PartlyTraced`) rather than projecting one piece or bridging the gap; gapped pieces are offered
  as one curve each (`SplitEdges::pieces`: the resolved piece first, the rest by distance from it,
  each captured afresh so it matches at both ends and stays on its piece; `document.md`). A
  section edge goes through the same joining without `SplitEdges` (its fragments are ambiguous
  matches only).
  `trace_edge` gives the app the same answer (`TracedEdge`) for a measurement's pick: found as
  one edge or as pieces, partly traced, or gone.
- A body's projected outline (`document.md`) holds an `EdgeReference` or `FaceReference` per curve
  and tells curves of one source apart by their order along the sketch and their number, since
  neither a silhouette line nor a stretch of an edge has a name of its own; the number changing
  fails the sketch.
