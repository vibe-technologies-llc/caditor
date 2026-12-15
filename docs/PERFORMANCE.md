# caditor performance

Where caditor is slower or heavier than it should be, with the measurements that show it.

Entries are tagged and ordered as `ROADMAP.md` describes.

## Kernel

- [medium · hard] A modelled thread is still slow to cut: in release an M4×20 shaft threaded its
  whole length took 0.22 s and an M8 bore 12 mm deep 0.11 s, measured once on a machine busy with
  other builds (0.26 to 0.32 s and 0.1 s when measured before). Back to back in the test profile,
  finding each crest as the flank's exact row rather than marching it (`ruled.rs`) halved both
  cuts (M4×20 0.53 to 0.26 s, M8 0.22 to 0.13 s) and took the 66 crest intersections of the
  M4×20 from 205 ms to 6 ms. Of the M4's cut before that, a fifth was tracing the flanks and the
  wall, an eighth healing (merging the turns of the land and of the root into one face each,
  joining the crest's pieces across the seam) and a tenth finding where edges meet faces;
  classifying (a few fragments, the rest taking their region's class) and validation (new faces
  only) are a few milliseconds each. These are now most of the cut. With the groove's far face
  exactly on the shaft (no 5 % reach) the crest would be the groove's own helix, but coincident
  faces were left out until they are known to hold on every face kind.
- [medium · hard] A boolean still makes passes over every face, edge and loop of the body that the
  tool leaves alone, though the geometry work on them is carried and no pass reads their samples
  or boxes their curves again, so a sequence of hole features still grows: in release, back to
  back on a machine busy with other builds, the 144th hole of a block takes 2.6 to 2.9 ms against
  4.2 to 5.3 before and about 1.05 for the first, and the 144 holes 300 to 330 ms against 420 to
  480 (`carry_tests::holes_drilled_one_by_one_and_blocks_joined_one_by_one_take_bounded_time`).
  Face boxes, classifiers, polygon indices, quiet loops' areas, sharpening, grouping and edge boxes
  now read what each pcurve and edge carries
  (`carry_tests::drilling_reads_the_samples_and_edge_boxes_beside_the_drill_alone`: 11,101
  samples and 61 curve boxes for every hole, where the 64th read 546,758 and 1,078). Earlier it
  took 4.9 ms before imprinting searched for points to split an edge at only along the edges near
  the tool (`carry_tests::drilling_searches_the_pooled_points_along_the_drills_edges_alone`), 11.7
  before a plane given a new loop was meshed with only the carried loops beside it and 12.5 before
  quiet loops were carried through untangling and validation. What remains of the 144th hole, by
  phase: `Plan::build` and validation about 1 ms (every vertex merged and every edge and face
  built again, validation's checks of every edge, loop and shell besides meshing the new wall and
  the loops beside it), splitting faces 0.65 (mostly the new wall's own tracing and untangling,
  with a pass over every face), healing 0.3 and selecting 0.25 (maps of every coedge's uses, built
  several times), imprinting 0.25 (every vertex pooled, every edge cut into its pieces) and the
  input's face boxes and classifiers 0.15 (a box per face from its coedges' boxes). Following the
  contact there needs the result to reuse the operand's arrays, names and validation for what it
  carries rather than build them again. A face of another surface than a plane given a new loop,
  such as a tube's wall drilled across, is still triangulated whole. A union touching one of 300
  separated blocks takes 2.6 ms (18.2 before the blocks it does not reach were left alone), mostly
  boxing, grouping and copying those blocks. A result of several shells, such as a block with a
  void inside, is still meshed whole for its volumes and placement.
- [low · medium] A lofted blend's boolean is still most of its cost: in release the fillet round
  the eight-edge rim of a pocket with rounded corners in a cylinder takes about 49 ms
  (`lofted_tests::rounding_the_rim_of_a_pocket_with_rounded_corners_is_timed`, ignored; 57 ms on
  the same machine before subdivisions were shared and flat spline spans seeded as runs), 30 ms of
  it the boolean, 10 ms rounding and 8 ms planning. About 16 ms of the boolean are the lofted
  faces' intersections with the cylinder and walls: 5 ms seeding, 5 ms marching and building the
  intersection curves, the rest clipping and recognising them; edge hits take about 6 ms,
  fragment selection and splitting about 3.5 ms each, and validating volumes by meshing about
  3.5 ms. Seeding is now mostly boxing and pruning subdivision pieces met for the first time
  (each lofted face meets two or three faces, so sharing its subdivision saved about 2 ms) and
  about 2 ms of leaf solves: 376 leaves gave 362 seeds for the 12 branches of 86 marched pairs.
  Skipping the leaves of a branch already found needs that branch traced during subdivision,
  ahead of the hints and of the isolated-touch search, which today see every seed before
  anything is traced, so it was left for the 2 ms it would save at most.
- [low · hard] More strips than six do not pay on the top of a plate with 113 holes (6,784
  points) on 16 threads of 8 cores, though a reach sized by the face's widest gap now keeps 95% of
  its triangles in twelve: each strip triangulates its core and a reach of about the widest empty
  disc each side, so twelve strips triangulate about two and a half times the face's points, and
  the serial steps (sorting along x with the gap estimate beside it, then the remainder, about
  0.3 ms together) bound the face at about 1.4 ms against 3 ms whole. Hard because a remainder made
  in parallel would need its own decomposition, and a narrower reach loses the triangles bridging
  between holes. The remaining exact in-circle predicates (under a tenth of tessellation time) are
  on cocircular boundary samples of mirror-symmetric holes, which no helper reaches.
- [low · hard] `SolidResult::cuts`/`joins` keep every tool solid with every history entry,
  though only patterns, mirrors and an open feature read them; a removal's tool shares little
  with the result, since a difference reverses the tool's kept faces and their pcurves (an
  addition's tool shares its kept faces' geometry, which the history counts once). Dropping them
  needs the feature's key to say whether anything wants its tools: a later pattern or mirror
  repeating it, and the feature open in the app, whose tools `Recomputer::mesh` meshes on request
  without recomputing. Adding a pattern or opening a hole would then evaluate the feature again
  and, as `same_shapes` compares tools, everything below it; the tools are usually a few faces
  next to the body, so this waits for a model where they weigh.
- [low · hard] A face's quadtree splits square cells, so a bump needing more cells one way only
  divides both, and a halving overshoots by up to twice: a flat sheet with one bump keeps its
  graded tensor rows because the quadtree would cost more there. Rectangular splits need a
  triangulation that keeps each cell's triangles inside it (Delaunay in cell space crossed 2:1
  rectangles). A feature narrower than half a coarse cell is found only where a cell's edge
  midpoint or centre lands on it (a 1 mm bump on a domed 100 mm sheet at a chord of 0.05).

## STEP import

- [high · hard] Reading a large STEP file is bound by its largest parts: the VZ330 reads in 38 s
  and its lead screw (406 faces, two helical spline flanks of 4 by 2519 control points) in 8.3 s
  alone, 1.6 s of it an exact build the file refuses, 3.5 s healing it extended (tracing its edges,
  loops and gap checks, each global projection onto a flank still about 265 evaluations) and 2.9 s
  in `find_crossing`, nearly all testing the thread's crest and root edges against the opposite
  flank. Opening the saved model takes 14 s on the computer that imported it (5.3 s to save), its
  1,200 texts read in parallel and trusted as checked (`checked_texts.rs`); on another computer
  each text is checked once, about 75 s, measured before the lead screw got cheaper.

## Interface

- [low · hard] A drag solution refacets only the entities it moved (`app.md`), but still rebuilds
  the dragged sketch's batch from every kept shape and uploads it whole, since a batch uploads only
  whole (`render.md`), and recounts the whole sketch's segments for its faceting
  (`SketchShapes::drawn_faceting`), so a drag frame on a large sketch still costs a pass over all
  of it.
- [medium · hard] A still frame of a large assembly is bound by its edges on the GPU: on the VZ330
  (3,977 bodies, 17.8 million triangles, 5.8 million edge segments, fitted at 1920×1080, 4x, RX
  9070 XT) a frame turning a little takes 21 to 25 ms on the GPU (8 to 10 without edges, 3 to 4
  with faces alone, coarser edge levels included) and 3.5 to 6 ms on the UI thread
  (`frame_costs_on_a_large_assembly`), against 29 to 30 and 16.5 to 18 ms before a mesh, a
  silhouette and a batch's lines each became one draw from shared slabs (`render.md`). Each batch
  is still a draw of its own, since its coarser levels lie after its full one and apart from its
  neighbours', edges of bodies large on screen still draw every segment, and meshes and
  silhouettes have no coarser level for bodies a few pixels across, where 1.9 million of the shown
  segments lie in 3,006 batches under 8 pixels. Levels laid out so that neighbouring batches draw
  as one, and a coarser mesh without a silhouette for bodies small on screen, would cut the rest.
- [low · hard] Snapping visits only the entities near the pointer (`snap_index.rs`), but the index
  is built by a pass over the whole sketch (bounds, the outline search for centres) each time the
  displayed sketch changes: once per committed shape, and once per solved sketch a drag shows, one
  pass in place of the several walks a frame took before but still linear in the sketch. The
  nearest lines for parallel and perpendicular inference reach `NEARBY_REACH` (400 points) round
  the pointer and the start, so at a view showing the whole sketch they visit about everything on
  screen. The body items are bounded (`body_snap.rs` `Bounds`) but a body or arc edge crossing the
  camera's near plane is scanned whole.


## Memory

- [medium · hard] The VZ330 assembly (3,967 bodies, 16.3 million triangles) holds about 5.4 GiB
  once imported (`import_costs`, `CADITOR_IMPORT_IN_THE_APP_ONLY=1`, resident after settling; a
  jemalloc heap profile attributes it). The largest part left is solids: each copy of a part keeps
  its own `Solid` (`Solid::imported` names faces after the copy's feature, and placed copies are
  `transformed` with new curves and surfaces), about 1.4 GiB beside one canonical solid per part
  when measured with 320-byte faces. Boxing the extrusion, revolution and B-spline surfaces has
  since brought a `Face` to 192 bytes (`Surface` 96, sized by cones and tori); an `Edge` is 208
  (`Curve` 96, its variants 48 to 88 bytes, nothing worth boxing, and the curve's 48-byte box kept
  so booleans stop boxing every edge again), and each pcurve keeps 48 bytes of summary (its uv box,
  length and shoelace sum) for the same reason. Sharing geometry between copies
  (names and placement over one solid) would save most of the rest but reaches every kernel reader.

## Sketch solver

- [medium · hard] Swinging or folding a 2,000-line zig-zag chain far from where it was drawn
  still costs 40 to 70 million work units in its first frame, nearly all of it `FROZEN`
  (`reach_tests.rs` keeps the 500-line cases): pulled behind its anchor past its reach 68
  million (`FROZEN` 63 million), folded back to a pointer within reach 59 million, straight up
  past its reach 52 million, down 39 million, against 14 million pulled ahead past its reach.
  There the cost is not convex, the Newton Hessian factors only under a shift and the steps gain
  a few percent each for most of `MAX_ITERATIONS`. Whether such a drag lands in its first frame
  hangs on `TURNING_SHIFT`: at 2e2 the swing behind the anchor runs out of steps 3,200 mm off the
  ray after 300 million units, while from 5e2 up the conflict diagnosis of a thousand-line chain
  stretched between held ends (`diagnosis_tests.rs`, which already needed all of
  `DIAGNOSIS_WORK`) runs out of budget.

## Builds

- [medium · hard] A release build is still bound by the app crate (`caditor`): under
  `codegen-units = 1` and thin LTO it is one LLVM module optimised on one thread, then linked
  on one thread, about 160 s and 120 s of a 340 s clean build on 16 threads (`build.md`). Moving
  `caditor-ui` and `caditor-desktop` out took about 45 s off; the rest is one cycle of 212
  modules and 193,000 lines (`model`, `selection`, `editing`, `commands`, `field`, `bodies`,
  `visibility`, `feature_fields`, `units`, `feature_tree` and `reference_picking` are the modules
  most others reach), so each further crate needs a seam cut first, bottom up: the view state and
  selection the tools read, then the tools, then the MCP server and the assistant, leaving the
  shell. The MCP server (20,000 lines) uses some 65 of the core modules and can leave only after
  them; leaving first would build the core twice in a test build, once for each crate's tests.
