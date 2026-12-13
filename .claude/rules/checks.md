---
paths:
  - "crates/caditor-checks/**"
---

# Checks

`caditor-checks` holds what `cargo test` and the fuzz targets share: the generators that turn bytes into
documents, sketches, sketch edits and profiles (`document/`, `sketch.rs`, `sketch_edit.rs`,
`profile.rs`, `arbitrary::Unstructured`, biased to near-coincident and aligned geometry), the
invariant checks (`invariants.rs`, `check_solid`, the expression target's `expression.rs`) and the
seeded property suites (`*_tests.rs`). `fuzz/` re-exports it, so a generator is written once
and a new `Edit` or `FeatureKind` fails to compile in one place (`ci.md`).

- Its lint list is the workspace's without `panic`, since an assertion that fails is its job
  (`every_member_inherits_the_workspace_lints` names the exception); indexing, `unwrap` and the rest
  stay denied.
- `addition` also builds, now and then, the chain a cache key can forget (`derived_chain`): a
  measurement writing a parameter, a parameter adding it to another, and a feature reading that
  one.
- `seeded::for_each_case` feeds `BYTES_PER_CASE` bytes from a SplitMix64 stream per seed into the
  generator and prints the failing seed; `CADITOR_CASES` sets the number of cases of every suite
  (the stress job runs 10,000), the defaults keep the suites to a few seconds each. A property is
  checked after every step, not once at the end, so the failure names the step that broke it.
- Random bytes reach few bodies, so each suite counts what it reached and fails below a floor
  (`FEWEST_BODIES_*`): a generator change that stops producing bodies fails the suite instead of
  letting it pass on empty documents. A suite whose default runs more cases than the stress job's
  `CADITOR_CASES` (the knot spans' 30,000) scales its floor by the cases it ran, so fewer cases
  never fail it for reaching less.
- Properties of `document_tests.rs` (after the random steps, a pass doubles the numeric part of up to
  `MOST_PERTURBED` parameters and compares again, since editing a value is what the cache keys must
  follow):
  - an incremental `Recompute` kept across the steps equals a fresh one on every feature's state and,
    for features up to date, result (`same_result`: sketches by solution and, when fully constrained,
    by position within `LARGEST_SHIFT`, since a warm start may settle free degrees of freedom
    differently; solids by body and shape; lazy display caches, reuse counters and id counters are
    not content). A failed feature keeps its last good result, so results of failed features are
    not compared; the words of a failure are compared too
    (`regressions/document/stale-body-name-in-a-failure.bin` is a model where the key forgot a
    renamed body);
  - every body validates, meshes watertight at `MeshQuality::COARSE` and has finite mass properties;
  - undoing every step restores the empty document and redoing them the last one;
  - a document saves and loads to the same content.
- `kernel_tests.rs`: every solid `profile::swept_solid` makes is sound, and for pairs of them placed
  at random every boolean that succeeds is sound and obeys the identities of volume (exact
  quadrature, `mass_properties_tessellating`): union plus intersection is the two volumes,
  intersection plus difference is the first, union commutes. A refusal is not a failure; the
  surveys of success live in `caditor-kernel`. A directed mesh edge must be matched by as many
  opposite ones (`invariants::watertightness`), not exactly one: profile regions touching along an
  edge make a legitimate non-manifold solid.
- `sketch_tests.rs`: solving a sketch twice gives the same geometry, a solved sketch solves again
  from its own result, and the second solve moves no point or radius by more than `LARGEST_SHIFT`
  (a micrometre; centripetal respacing leaves tens of nanometres). Sketches with control points
  within a micrometre of each other are skipped, since a one-point spline has no side or tangent.
  The seeds beyond which these still fail are in `docs/BUGS.md`, so `CADITOR_CASES` stays under
  them. `regraded` gives those sketches splines of random degrees, open and closed, after they are drawn (so the
  pinned seeds keep their meaning), and a solved one must stay put too; one test holds
  `caditor_sketch::MAX_DEGREE` equal to the kernel's `MAX_SPLINE_DEGREE`.
- `sketch.rs` draws each span of a knotted spline from eight bytes and keeps a valid draw to one of
  53 binades below 2 (`knot_span`: its mantissa kept, its exponent taken modulo
  `SPAN_BINADES`), so spans differ by less than 2^53, the range a sketch holds: control points
  inserted again and again at one spot narrow a span to about 1e-17 of the spline before insertion
  is refused, and trim takes its spans from knots already apart. Spans across f64's whole range
  lose the short ones in the knots' sums, which on a closed cubic puts four knots on one value, a
  curve no sketch edit makes and a sketch refuses (`CollapsingKnotSpans`, `sketch.md`); a draw
  within the bound whose knots still collapse (a closed spline's short span shifted by a turn) is
  refused when inserted, like an invalid one.
  Invalid draws (negative, zero, NaN, infinite) are kept as drawn, so refusals stay covered.
  `every_knotted_spline_drawn_has_spans_a_sketch_can_hold` holds the bound, and
  `a_closed_knotted_spline_held_from_a_corner_of_a_polygon_stays_put_when_solved_again` replays
  seed 9747 of the graded suite, whose spans of 9e-111 to 5.7e192 the bound brings within it.
- `sketch_tests.rs` also runs the `sketch_edit` fuzz target's check over seeded cases: a refused
  edit leaves the sketch as it was and an applied one keeps its use counts equal to a count from
  scratch, with at least `FEWEST_EDITS_APPLIED` applied edits of every `EditKind`.
- A split looks for a point lying on a curve among the sketch's pairs only while their work, the
  loose points times the defining points of the curves (`split_work`), stays within
  `MOST_SPLIT_WORK`; past it one curve is chosen and only a run of the loose points is tried, as
  many as `MOST_SPLIT_WORK` over the curve's defining points, starting where the input says
  (`window`). Each `check_split` of a spline costs a closest-point search over its samples, so
  before the window four offsets of a fit spline (1,666 points, a 513-point spline) tried every
  point and took 12.3 million `tally` units and 1.9 s in release, now 2.3 million and 36 ms
  (`a_split_looks_for_its_point_among_the_fit_points_of_long_offsets_in_bounded_work`).
- `expression_tests.rs` runs the `expression` fuzz target's check over its committed seeds.
- `regressions/<suite>/` holds inputs that once broke a fuzz target or a suite, replayed by
  `every_input_kept_in_the_regression_folder_still_holds` through the same checks, and
  `regressions/sketch_edit/` by `every_sketch_edit_input_kept_in_the_regression_folder_still_holds`
  through `edited_sketch` (a timeout's slow edit also gets a `tally` bound in the crate doing it,
  as `offset/tests.rs` and `trim/spline/tests.rs` do; a slow generator step is bounded here through
  `caditor_sketch::fuzzing::measure_work`, the solver's tally, which counts in `fuzzing` builds
  too). A crash libFuzzer finds in `document` or `sketch_edit` is copied
  there (`fuzz/artifacts` is not tracked), next to the fix.
- Evaluation is bounded by a poll count (`POLL_LIMIT`) rather than a clock, so a case never gives
  different answers on a loaded machine; a case that exhausts it is skipped.
- A property that fails on inputs the model should handle is a finding: record it in `docs/BUGS.md`,
  keep it as an ignored test, and leave the passing suites asserting only what holds.

## What the suites were shown to catch

Each past fix was reversed in the source and the suites run; a mutation that survived got a better
property or a pinned input.

- The stale parameter fingerprint of a parameter derived from a measurement (`988545dd`) fails the
  incremental suite at seed 12 only once `addition` offers the chain (`derived_chain`: a measurement
  keeping `measured`, `derived = measured + spare`, a datum point offset by `derived`); 2,000 and
  6,000 random cases passed without it. `stale-parameter-derived-from-a-measurement.bin` replays
  it. Seed 395 looked like a catch but was a sketch with free degrees of freedom solved differently
  warm and fresh, which is by design, so sketch geometry is compared only for fully constrained
  sketches.
- A failure's words naming a feature that a face reference only mentions (the pattern or maker of
  the face's origin, deleted or renamed since) survived until the key held `dependencies()` names
  rather than `features()` names (seed 95, `stale-origin-name-in-a-failure.bin`).
- A healing keeping the whole feature it checked made a feature hidden since its references were
  healed compare unequal to the fresh pass's (seed 1652, `stale-visibility-in-a-healing.bin`);
  `Healing` keeps only the feature's id and the kind it checked.
- A failure naming the feature that consumed a body kept that name after the consumer was suppressed
  (seed 9268, `stale-consumer-in-a-failure.bin`) until the key's upstream held every feature of the
  view, the consumers of its bodies included.
- The undo that could not be applied around configurations and moves (`b94cd16b`) fails the undo,
  save, soundness and recompute suites alike, with the generator's `check_inverse` naming the edit.
- An exact mass reading short where a face falls back to its mesh failed the boolean volumes at
  seed 6413 of the stress job (intersection plus difference 3108.31 against 3111.06): the
  difference's torus face missed the boundary integral's tolerance and took its triangles at the
  suite's `CHORD`, 2.75 short, while the boolean was right. Accepting a boundary piece within
  `BOUNDARY_NOISE` fixed it (`kernel.md`); `kernel_tests.rs` replays the seed and asserts no face of
  its union, intersection or difference is meshed.
- A sampled loop winding against its curves failed both kernel suites at seed 4853 of the stress
  job ("the edge 0->2 has no opposite"): a quarter revolve of a 0.005 mm wide sliver between two
  crossing pieces of one spline, whose end cap's single chord of one piece passed beyond the other's
  samples, so the cap's triangles faced the same way as the revolved faces'. Parting such a loop
  like a crossing fixed it (`kernel-tessellation.md`); `kernel_tests.rs` replays the seed through
  the soundness of the solid, of its unions and difference, and the volume identities.
- The menu bar's gear dropping its command (`49903142`) fails the button sweep and the harness's
  dropped-command guard in `app-tests.md`, with no test written for the gear.
- Layout regressions of a side panel (`73c8123c`, the parameter table's names) are caught only by
  their own tests and `large_interface.rs`: the sweeps lay out windows, not side panels.
