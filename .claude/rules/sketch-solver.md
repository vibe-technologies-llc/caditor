---
paths:
  - "crates/caditor-sketch/src/solve/**"
  - "crates/caditor-sketch/src/sketch.rs"
  - "crates/caditor/src/drag_solver.rs"
---

# Sketch solver

## Solving

- `solve` evaluates dimensions first; lengths are at most `MAX_LENGTH`, a huge value refused in
  words rather than overflowing the solver's scale.
- Damped Gauss-Newton with minimal-norm steps per independent part: SVD up to `DENSE_LIMIT`
  variables, above that `Jᵀ (J Jᵀ)⁻¹` of the normalised rows through a sparse Cholesky of their
  Gram matrix (`sparse::Gram`, shifted by `STEP_SHIFTS` of its typical diagonal in turn, the first
  none, until it factors), with a sparse factorisation for the analysis (`sparse.rs`). CGLS steps
  instead when the Gram matrix, or the clique of the rows sharing its busiest variable, would cost
  more than `GRAM_ITERATIONS` CGLS iterations, checked before it is built and again as it factors:
  a point shared by hundreds of equations makes their rows one dense block (a 300-line star on one
  free point solves in about 600,000 units, where its Gram matrix would take 75 million a step to
  factor). Elsewhere CGLS loses: on a nearly singular Jacobian, a chain pulled straight against a
  held end, it runs to its `4 n + 100` iteration limit, 160 million units for one step of a
  2,000-line chain whose Gram matrix factors in about 130,000. Every equation has an analytic
  gradient.
- When a whole Gauss-Newton step does not lower the cost, the step is Newton's on the cost
  (`numeric/newton.rs`): near a least-squares point that cannot reach zero the Jacobian is nearly
  singular along what only the residuals' curvature resists (a chain bending), so a Gauss-Newton
  step there overshoots and its line search crawls. The Hessian is the Gauss-Newton term plus each
  residual times its second derivatives, by finite differences of the analytic gradients (`PROBE`
  of the part's scale) with columns sharing no equation perturbed together, so a part costs a few
  linearisations. It is factored by sparse Cholesky (`sparse::Cholesky`, in the analysis's
  minimum-degree order) under a Levenberg-Marquardt shift, raised from `LEAST_DAMPING` until it
  factors and the whole step lowers the cost, then lowered as far as the model predicted the fall
  well. The shift is the typical diagonal plus a turning metric: each residual's own second
  derivatives (the same probes, unweighted), every eigenvalue of its block taken by size, summed
  and scaled to `TURNING_SHIFT` times the typical diagonal. An identity shift damps a long chain's
  slow bending modes as hard as its stiff ones, so the steps crawl a percent at a time; the metric
  resists each link turning instead. Its weight is a trade: lower, a chain swung behind its anchor
  crawls again; from 5e2 up, a conflict through a thousand-line chain is no longer diagnosed
  within its budget. Columns with no scale (held at a parameter bound, or a `FROZEN` target) get
  the typical diagonal so the unshifted model factors. A step is capped by its largest single move
  (`MAX_STEP` of the scale) as reaching's are, not its norm. After a Newton step the next tries
  Newton first; a Gauss-Newton line search stays the fallback, and solves whose Gauss-Newton steps
  all land whole are unchanged.
- Convergence is checked after every step and cancellation before it (and before each further Newton
  shift), so the diagnosis budget counts steps taken; the analysis polls cancellation before each
  part, constraint and null-space solve. Tests bound cost with `solve/tally.rs` work units (`fit.rs`
  adds its passes over the samples, `offset/around.rs` its curve evaluations and segment tests,
  `intersect.rs` its samples, the chord blocks and chords it tests and its Newton steps,
  `sketch.rs` the entities or constraints each lookup of users walks), never wall-clock time. The tally counts in tests and with the `fuzzing` feature, where
  `fuzzing::measure_work` lets `caditor-checks` bound a generator's edits by it; elsewhere adding to
  it is free.
- An attempt ends converged, at a least-squares minimum, pressed against a collapse (such a minimum
  with a moving line or arc span, or a radius, near the collapse length) or unfinished. A minimum
  is a Newton step under the least shift predicting under a billionth of the cost
  (`SETTLED_FALL`; Newton converges quadratically there, so it costs a step or two, and a `FROZEN`
  pose settled from a looser minimum leaves bends that reaching straightens slowly), no step
  lowering the cost, or three steps each gaining under a thousandth. Retries
  perturb each part by a fraction of its own extent.
- Each part solves at its own scale (largest coordinate or length dimension, at least 1, rounded up
  to a power of two; `system.rs`), which sets tolerance, step limit and degenerate lengths. A part
  has converged only when its residuals also hold at the scale of where it landed when that is
  smaller (`System::context_at`), and only when its spans clear a collapse at that scale when it is
  larger, since solving the result again starts at that scale: a conflict of 1e-9 mm passing at the
  drawing's scale of 16 would otherwise fail from its own solution, and a line left at 1.7e-8 mm,
  clear of a collapse at 16 but not at 32, be refused from it as having no length.
- Parts (`numeric::Parts`) are worked out once per solve from the starting values and shared by
  memo, solver and analysis; only a sketch with spline parameters redoes them from current values,
  since a parameter moving along its spline changes which control points its equations reach.
- A `Component` lists the spans with an end among its variables (`System::spans_at_variable`, both
  coordinates of each end, since a point's x and y may fall in different parts), so collapse checks
  look at a part's own spans.
- A solve that would collapse a line or an arc's radius to nothing is not converged, reported as a
  conflict; if it already had no length, `SketchError::NoLength` naming it. The same holds for a
  part solved by diagnosis (`diagnosis::Found`) alone: its probe judges collapse against the drawn
  positions of the other parts, so after applying every `Found` the combined solution is checked
  again and a collapsed span is a `Conflict` naming the failed parts' constraints, never a solved
  sketch with a line of no length.

## Dragging

- A `Drag::Text` (a height and angle wanted) or `Drag::Gear` (a pitch radius and turn wanted) is
  no solver target: `solve_from` and `solve_geometry_from` first pose the sketch (`solve/pose.rs`,
  `Sketch::poses`, from the cached text sizes and gear values), writing each wanted value as a
  literal in the unit it was written in (millimetres or degrees otherwise) where its expression
  uses no parameter and keeping it otherwise. A spur gear's module, root fillet, bore and backlash
  scale together by the pitch radius wanted, and not at all when its module uses a parameter; a
  sprocket's size stays, its chain setting it. A meshing gear posed with its driver turns its
  direction by what the driver actually turned and scales its bore by what the driver actually
  scaled, so the pair turns and scales as one; partners of a posed driver take its new values.
  Targets are absolute, so posing the last frame's solution again is the same pose.
- `solve_dragging` takes `Drag`s (a point or a circle's radius with its target). It starts from the
  targets and first holds them there (`FROZEN`, one attempt without the perturbed retries
  (`Solver::retrying`): a pointer past what the geometry reaches fails every retry too, a third
  of a chain's frame); when that cannot work they are only `STIFF` times as willing to leave their
  targets as free geometry is to move. Geometry already satisfying its
  constraints does not move; under-constrained geometry moves as little as possible.
- A part above `DENSE_LIMIT` whose `FROZEN` solve fails, and whose only held variables are
  dragged ones, is not solved `STIFF`: the pose `FROZEN` ended at, pressed toward its targets, is
  settled onto the constraints with everything free by the reaching step's restoration
  (`Solver::settle_onto_constraints`, from the frame's `REACH_WORK`), and reaching goes on from
  that or the drawn pose, whichever lies closer. From the targets, `STIFF` retraces `FROZEN`'s
  descent with the targets all but held, about twice its work (17 million units on a 2,000-line
  chain pulled past its reach) for a pose reaching mostly discards. Only a part that does not
  settle is solved `STIFF`, and parts up to `DENSE_LIMIT` always are.
- A part whose `STIFF` solve fails (a pointer past what the geometry reaches) solves from where it
  was drawn (`solve_from_drawn`); only a part failing from both is diagnosed. Every part with a
  target then reaches toward it (`numeric/reach.rs`) from whichever of its solved and drawn poses
  holds and lies closer (the drawn one is the last frame's while dragging): the closest
  least-squares pose. A first-order step cannot tell an arm turning toward the pointer from one
  bending away, so each step is Newton's on the constraints, curvature being the targets' plus the
  constraints' second derivatives weighted by their least-squares multipliers, by finite
  differences of the analytic Jacobian (`PROBE` of the part's scale). Every accepted pose is a
  solution.
- Up to `DENSE_LIMIT` variables the step is exact: Newton in the null space of the normalised rows
  (SVD), negative or flat curvatures replaced by their size or `FLATTEST`, projected back onto the
  constraints by unit-weight Gauss-Newton and halved until the pose holds and lies closer.
- Above it (`numeric/reach/augmented.rs`) nothing is dense. The multipliers come from a sparse
  Cholesky of the Gram matrix `J Jᵀ` (`sparse::Gram` under `GRAM_SHIFTS`); the step is Newton's
  on the augmented Lagrangian at the current pose, `(H + ρ JᵀJ) p = -(g + Jᵀλ)` with `ρ`
  `AUGMENTATION` times the steepest curvature, factored by `sparse::Cholesky` (the multiplier
  Hessian probed by colour as in `newton.rs`) under a shift from `LEAST_SHIFT` of that curvature,
  raised until it factors, then its remainder off the null space removed through the Gram factor. A
  tiny shift matters: a long chain turning about its end bends in modes whose curvature falls with
  the square of its length. Steps are capped by
  their largest single move (`MAX_STEP` of the scale), not their norm, since swinging a long chain
  moves everything. The step is halved (each step starting from twice the last fraction) until a
  restoration lands closer: Gauss-Newton corrections in the metric of the constraints' own
  unit-weight curvature plus `RESTORING_SHIFT`, `(M + ρ JᵀJ) Δ = -ρ Jᵀc`, refactored each
  correction and each required to halve the residuals, until every residual is within `CLOSE_SHARE`
  of the tolerance (stopping at the tolerance itself lets the steps creep along it). The
  minimal-norm correction fails there: in a chain of nearly parallel links it shortens them by
  folding the joints sideways, amplified with the chain's length, where the metric pulls each link
  back along itself.
- A frame's reaching stops once it has spent `REACH_WORK` units (`ReachWork`, counting what
  `tally` counts, refused factorisations and orderings included); the pose it stops at holds and
  the next frame goes on from it. A 500-line zig-zag chain dragged past its reach lands on the ray
  toward the pointer at full extension in about 2.2 million units for the whole frame (`FROZEN`
  1.4 million, settling 0.4 million, reaching 0.5 million), a 2,000-line one in about 14 million
  (`FROZEN` 8.5 million, settling 1.9 million, reaching 3.2 million; an ignored test in
  `reach_tests.rs`, run nightly). Swung behind its anchor past its reach the 500-line chain lands
  in about 6 million and folded back to a pointer within reach in about 3 million. Each further
  frame of such a drag, from the last frame's stretched pose, is reaching alone: about 0.9
  million units on 500 lines and 5 million on 2,000 (1.7 and 8.7 million when it went through
  `FROZEN` and settling again).
- A drag's memo remembers a part that ended a frame beyond reach (`SolveMemo::beyond_reach`): one
  above `DENSE_LIMIT` held only by dragged variables whose targets it did not meet within the
  tolerance, keyed by the dragged variables' names and the part's memo `Key` taken at the pose it
  ended on, with the targets it was aiming at. The next frame, starting from exactly that pose
  (the app solves each frame from the last one's sketch and memo), skips `FROZEN`, settling and
  `STIFF` for it and reaches from the drawn pose, as long as the new targets lie on the far side of
  the last miss (`(new target − drawn) · (last target − drawn) > 0`, the supporting half-plane of a
  convex reach), since a pointer pulled back within reach gets `FROZEN`'s nearer pose. Any change
  to the part's entities, constraints, dimensions, scale or pose, or another dragged point, misses
  the key; a frame meeting its targets remembers nothing.
- `drag_solver.rs` runs it on its own worker thread through `solve_geometry_from`: the same solve
  without rank and degrees-of-freedom analysis, returning a memo whose parts are marked not
  analysed, so they warm-start a later solve but never stand in for its analysis.

## Equation forms

- Two-branch equations take their branch from the starting geometry, so a solve never flips:
  tangent side, signed and horizontal/vertical distance, the side of a circle or line a point keeps
  its distance on. Internal circle tangency instead follows whichever circle is currently larger.
- A tangent whose curves share a point (directly or through coincidences) is the radius there
  perpendicular to the line (or both radii along one line), keeping full rank where the distance
  form has none. A zero distance between points is solved as a coincidence.
- A line tangent to a spline at a point of the line held on the spline by a `Coincident` is the
  spline's tangent along the line at that coincidence's own parameter (`held_contact`,
  `Form::SplineAlongLine` alone, no parameter of its own), when the spline already runs along the
  line there at the start (sine within `HELD_CONTACT_SINE`; `Joints::holders_on` names the
  coincidence): a contact parameter of its own would be a double root there, its row the sum of
  the coincidence's, so the tangent took no freedom. Otherwise, as a line from a point on an
  S-curve tangent to another bump, it keeps its own contact; the branch comes from the starting
  geometry, so a solve never flips it. Trim turns a cut fit spline's handle into such a tangent.
- Likewise a line tangent to a fit spline at one of its fit points lying on the line (an end of the
  line, a point held on it, or the origin on either axis: `Joints::points_lying_on`) is the
  spline's tangent along the line at that fit point's own parameter in the round's layout
  (`System::fit_parameters`; `SplineAlongLine` takes a `ParameterHandle`, a variable or a fixed
  value), where the fit point's `Form::Through` rows already hold it on the curve. It applies when
  the spline runs along the line there at the start (`HELD_CONTACT_SINE`) or when the nearest turn
  of its distance from the line, `slope² / (2 |curving|)` across the line at the fit point, lies
  within `HELD_TURN_GAP` of the spline's scale: a contact of its own converging onto the fit point
  is a double root, its row the sum of the point's interpolation row and its coincidence, so
  Gauss-Newton creeps onto it over the spacing rounds and stops about 1e-3 rad off, then creeps
  again when solved from its own result. A spline crossing the line at the fit point and touching
  it elsewhere keeps its own contact.

## Splines (`solve/spline.rs`)

- `System::add_splines` builds every spline's `SplineHandle` once, before the constraints (control
  point handles, degree, knots, weights); the forms read only the handle, so each constraint works
  on every kind. Open control spline: its points; closed: its points taken round again (`points +
  degree` handles on `periodic_knots`, gradients arriving at each copy); a piece
  (`SplineKind::Piece`) its points on `piece_knots`; a knotted spline (`SplineKind::Knotted`) on
  `span_knots`; a graded one (`SplineKind::Graded`) on `graded_knots` at its own degree, or closed
  on `looped_knots` at its own degree (`looped_handle`, as a closed `Knotted` is at degree 3);
  conic: three points with rational weights, from the active `Rho` dimension else the stored rho,
  and `Key::weights` holds them in the memo key since rho is no variable.
- A fit-point spline's control points are variables of their own (`System::hidden`,
  `Variable::Control` in the memo, counted in `entity_variables`), started from the interpolation of
  the fit points, which implicit `Form::Through` equations hold on the curve (an open spline shares
  its end points and holds the inner ones, a closed one holds all). Knots and parameters are the
  `FitLayout` where the solve starts. It counts two degrees of freedom per fit point, which take
  constraints and dimensions like any point.
- A fit spline with active tangent handles (`System::handled_fit`) takes the
  `HandledLayout` of its handles where the solve starts: one hidden control point more per handle,
  the inner fit points held by `Form::Through` as before (an open spline sharing its end points; a
  closed one hiding every control point, holding every fit point, and wrapping the controls into a
  periodic `SplineHandle` over the layout's knots), and each handle by two `Form::Through`
  rows (the handle's end equals its anchor plus `arm` times the derivative's basis weights over the
  control points), kept in `System::handle_forms` and owned by the `SplineHandle` constraint, so a
  conflict names it. A handle adds two variables and two rows: the spline's freedom is unchanged
  and the handle line's free end brings its own two. A layout that will not solve leaves the
  spline unhandled, as `Sketch::spline` draws it.
- A centripetal spline's knots and fit parameters depend on its fit points, which no equation
  differentiates, so `solve_with` solves in rounds: when the solved fit points give knots or fit
  parameters more than `KNOT_SETTLING` from the round's start (`respaced`,
  `FitLayout::settled_against`; an open spline of three or four points has no inner knot, so only
  its parameters show the change), it solves again from the solved sketch with centripetal fit
  points held stiff (`spaced_fit_variables`, frozen first like dragged points), at most
  `SPACING_ROUNDS`, the last system finishing the solve. A part failing with its fit points stiff
  solves again from the round's start with only dragged points stiff (`solve_again_from`) before
  it is diagnosed. A point on the spline then lies on the drawn curve.
- Centripetal fit points held coincident (one `Joints` class) are made one point after each round's
  solve, every one taking its class's first point where it lies within the part's tolerance
  (`join_coincident_fit_points`), before the knots and measured distances are checked. The
  spacing gives coincident points a step of `SHORTEST_GAP_SHARE` of the mean (`sketch.md`), and
  the drawn curve through points that far apart in parameter but 1e-12 mm apart in place bends by
  their gap over the product of those steps: a spline through `[a, a, a, b]` whose coincidences
  held only to the tolerance bent 1e-5 mm along its straight part, and solved again from its own
  result it moved by as much.
- The rounds are a fixed-point iteration, and some settle slowly: a tangent held at a fit point
  turns with the knots of the chords beside it, so each round restoring it moves the fit points
  about half as far as the round before, and eight rounds left tens of micrometres for the next
  solve to move. So when two consecutive rounds moved the centripetal fit points in nearly the
  same direction (the second off the first's multiple by at most `STEADY_TURN` of its length) by
  a ratio up to `STEADY_RATIO`, the next round starts from the fit points carried on by the
  geometric remainder of the last step, `ratio / (1 − ratio)` of it (Aitken's extrapolation,
  `Respacing::next_start`), and the ratio is measured afresh over the next two rounds. Only fit
  points move; the round's solve restores whatever the extrapolation strained.
- A spline's ends (`SplineEnd`) take their legs from the handle (`end_legs`), so tangent or
  curvature at a fit-point spline's end uses its hidden control points and a conic's end curvature
  its weights (`end_factor` of the knots at that end, times `w_end w_after / w_next²`). Closed
  splines have no ends; their handles are `periodic`.
- Curvature at a clamped spline's end is `end_factor` times the cross product of its first two
  legs over the first leg's length cubed. `Curvature` with a line holds the first two legs
  parallel; with a circle or arc, `Form::EndCurvature` holds curvature times radius at the side the
  centre started on; between splines, `Form::MatchedCurvature` holds the two curvatures, each
  measured going into its spline, opposite.

## Curve parameters (splines and ellipses)

- Some constraints get a parameter of their own along a curve: an extra variable after the
  geometry's, counted in the degrees of freedom, never perturbed, kept in the `SolveMemo`
  (`System::parameters` lists each constraint's). A spline's is clamped (a point held beyond the end
  of a spline that cannot move is a conflict); a closed spline's and an ellipse's wrap
  (`System::wrapping_parameters`: taken modulo one turn after each step, never pushed against a
  bound), so a point slides across the seam. An ellipse's is its angle over the whole ellipse, as a
  point on an arc lies on its whole circle.
- It starts at the closest point (or the stationary point of the distance to the other curve),
  refined by Newton so geometry that already holds does not move (only a refinement that settles is
  a candidate of its own: one still creeping after `REFINEMENTS`, as at a cusp where the first and
  second derivative vanish, is the sample it started from, never a parameter chosen by the rounding
  of the distances. Settling is a step within `f64::EPSILON`, or one within `ROUNDING_STEP` no
  shorter than the one before: Newton on a converged point can cycle between two floats a few ulps
  apart, and taking that for creeping started a point lying exactly on a spline at the sample beside
  it, so the solve pulled point and curve together by millimetres; a clamped end counts as
  stationary when the Newton step there is within `SETTLED_AT_END`, so a spline square to a distance
  at its end keeps that end over the other end tied with it); among starts equally near (within
  `TIE`) one with a non-vanishing first derivative wins, and where it vanishes a tangency uses the
  second derivative, never a fixed fallback. A step pushing a parameter already at an end of its
  range further out is retaken with it held.
- Along a straight spline parallel to a line every point is a stationary point of the distance, and
  which one a start takes is rounding unless something decides it. An end whose sample is level
  with the next `LEVEL_END_SAMPLES` within `TIE` of the polygon's size counts as stationary
  (`level_end`; Newton there has no curvature to settle on, so the end the solve held was dropped
  for a stationary point of rounding beside a tip), and among tied stationary starts of a tangency
  or gap the longest tangent wins: a tip, where the tangent shrinks to nothing, holds its direction
  only to rounding, and the hidden controls beside coincident fit points to their interpolation
  rows' weight (about 1e-3). A centripetal spline through `[a, a, a, b]` held 5.5 mm from a line
  started its second solve from such a point beside the `a` tip instead of the `b` end its first
  solve held and moved by 3e-6 mm. Neither rule alone holds: the level end alone takes a closed
  spline's seam at its coincident points as readily as its `b` tip, and solved again from the seam
  the tip came nearer and the spline moved 0.02 mm.
- Each refinement stays between the samples beside the one it starts from (`Bracket`), on the
  stationary point of that sample's kind: from a sample lower than both neighbours a Newton step is
  taken only where the distance curves upward and lands inside the bracket, which the slope's sign
  at each step narrows, else the step goes to the bracket's middle (the reverse from a higher
  sample; from a level one plain Newton). A step within `ROUNDING_STEP` stays Newton's wherever it
  lands, since there the slope's sign is rounding and narrowed the bracket to two floats that every
  step then missed, so a refinement onto a spline's end never settled and a distance held there
  moved by 30 µm when solved again. Settling counts only after a Newton step. Pure Newton
  from a sample where the squared distance curves downward climbs to the stationary point beyond
  it: on a closed fit spline retracing itself (`[a, b, a, c, c]`, evenly spaced) a point lying on
  it 0.07 mm from `a` refined from both nearest samples to stationary points farther than the
  samples, so the solve started at a sample 0.06 mm off and moved the spline by 2.2 µm when solved
  again from its own result.
- Newton creeps toward a multiple root of the slope: at the tip of a spline running out and back
  along one segment (a control spline through `[a, b, a, a]`) the tangent vanishes, the squared
  distance is quartic and each step takes two thirds of the error, so a point held on the tip
  started its second solve at the sample beside it, 0.028 mm off, and moved 4.4 µm. Once two Newton
  steps in a row shrink by a ratio `r` whose `1 / (1 - r)` lies within `MULTIPLICITY_SLACK` of a
  whole number above one, a refinement scales its steps by that order (`Multiplicity`), and drops
  the scaling when a step turns back or stops shrinking, as overshooting a simple root does. Close
  to such a root rounding decides the slope's sign over far more than `ROUNDING_STEP`, so the
  steps stop being admitted and bisect; a bracket the slope's sign has narrowed from both ends to
  within `ROUNDING_STEP` has a stationary point inside and settles at its middle
  (`Bracket::closed_on_a_turn`).
- A degree-one spline is a polyline whose corners (its ends included) are its control points: there
  the distance to anything turns with no stationary point and the tangent jumps. So the starts
  also sample its knots (`corners_of`), a corner counts as stationary, and among starts equally
  near a corner wins (a side parallel to a line ties with its ends). A corner is a start where it
  is an extremum of the samples within `TIE` of the polygon's size (`is_extremum`'s slack): along
  a side lying on or parallel to a slanted line the distances differ by rounding alone, and an
  exact comparison left neither end of that side a start, so the gap was measured from another
  corner and solving moved the polygon by millimetres. A `Distance` from such a spline to a
  point, line or circle starting at a corner takes no parameter: it is the plain distance from
  that control point (`HeldCorner` in `System::corners`, as `PointDistance`, `LineDistance` or
  `CircleDistance`), re-measured after the solve like a parameter's. The tangency forms there
  would square the side after the corner to the gap, turning a polygon already at its distance by
  tens of millimetres, and solved again from its own result a start on the far corner of the side
  the first solve squared took the next side's tangent and turned it again. A point distance of
  zero is a point on the spline and keeps its parameter.
- A side of no length, a degree-one spline's control point repeated beside itself
  (`[a, b, c, c, d]`), is no side: the solver's open polygon drops the repeat and its knot
  (`handle_without_sides_of_no_length`, the rest of the parameter range spread over the side
  after it), and so does the curve `spline_gap` measures (`curve_without_sides_of_no_length`).
  Over such a span the tangent and second derivative vanish, so the tangency forms held the
  circle square to their fixed fallback direction there, and a parameter that reached it (the
  diagnosis' mid-range start lands on it) solved a circle through the repeated corner, crossing
  the polygon; the samples lying flat along it made that corner a touching start, so the gap
  measured nothing and solved again the circle moved 0.73 mm onto a side. Without the span, a
  circle crossing the polygon at a corner measures a miss and the rounds solve it onto a side. A
  closed polygon keeps its repeated points.
- A `Tangent` between a degree-one spline and a line lays a side along the line, collinear: it
  takes no parameter but the side at the touching start's corner most nearly along the line
  (`HeldSide` in `System::sides`, the side's two control points `OnLine`), unless the spline ends
  on the line or a point held on both makes it a held contact. The tangency forms at a corner took
  the tangent of the side after it, so a polygon with a side already on the line was turned by 10
  to 22 mm whenever the start fell on that side's far corner (the closing side of a closed
  polygon, whose far corner is parameter 0); and on a side the parameter is free along it, a
  freedom no geometry has, so the tangent took one freedom where a side on a line takes two. A
  tangent to a circle keeps its forms: the circle touches a side inside it, where the polygon is
  smooth.
- A parameter is a variable the solve may slide along its curve, so it can settle at a stationary
  point other than the one the dimension means (the far bulge of a closed spline instead of the
  nearest). After a solve, a distance from a spline, a tangent between a spline and a line or
  circle and a point held on a spline are measured on the solved geometry (`Sketch::measured`,
  `spline_gap`, `closest_on_curve`); one missing its value or contact by more than
  `DISTANCE_SETTLING` solves again from the solved sketch, whose parameters then start at the
  nearest stationary point, at most `PARAMETER_ROUNDS` times (`misses_a_measured_distance`).
  A distance from a spline to a line it crosses holds one bulge at the value while another comes
  nearer, round after round, an alternating projection that closes in linearly (about 190 rounds
  for a closed fit spline through a rectangle's corner dimensioned 7 mm from its side), so after
  `PARAMETER_ROUNDS` the rounds go on in windows of that many while the worst miss of a window is
  at most `CONVERGING_SHARE` of the window before it, up to `MOST_PARAMETER_ROUNDS`. One still
  missing when the rounds stop is a conflict naming it, never solved.
  Measured values are the ones the canvas shows, so what is drawn and what is held agree. Ellipse
  and circle gaps are not re-measured: their start heuristic can pick the far tip, and a correct
  solution would be moved onto it.
- Forms read a `CurveHandle` (a spline's or an ellipse's) evaluated at its parameter (`CurveAt`:
  point, tangent, second derivative, gradients pushed into the handle), so the same forms serve
  both. A spline's direction there is its tangent, else its second derivative, else the fallback
  the form was built with, each taken only above the degenerate length: a spline whose control
  points all coincide has derivatives of rounding noise, which would turn the direction with every
  evaluation. That fallback (`start_tangent`) is likewise the tangent or second derivative at the
  start, else the direction holding the drawn geometry: square to the offset to a point, along a
  line, across a circle's radius, so a spline collapsed to a point measures a plain distance.
  Spline cases: a point on a spline, at a distance from it (`Form::SplineFoot` square to it there,
  `Form::SplineDistance` signed distance along its normal on the starting side), a tangent
  between a spline and a curve not sharing one of its end points, a distance from a spline to a
  line or circle (the tangency forms `Form::SplineOnLine` and `SplineOnCircle`, which carry a side
  from the start and the value, tangency being side 1 and value 0, with `SplineAlongLine` or
  `SplineAcrossRadius` keeping it square to the gap). Those two take the tangent's direction only
  where rounding cannot turn it by more than `FINEST_HELD_TURN` (`SplineAt::heading`: longer than
  the rounding of its control points, `tangent_rounding`, over that turn); a shorter one is held as
  the tangent itself over that length, the derivative of the distance along the curve. At a tip
  where a spline turns back (a closed fit spline retracing itself, `sketch.md`, or an open one whose
  hidden controls bunch beside coincident fit points) the tangent vanishes and the tip is a
  stationary point of the distance whichever way its arms point, while its direction is rounding
  noise or the arms' and no solve could hold it.
- Two curves sharing no point take a parameter on each (`pair::closest_pair` over `pair::Course`,
  `System::pair_parameter_start`, in the constraint's order). Every local minimum of the sample
  pairs' distances (`Grid::lowest`, a level stretch counted once, an ellipse's samples wrapping) is
  refined by Newton on the squared distance (its sample kept where that went farther), and
  among the refined pairs within `TIE` of the nearest the one whose directions (tangent, else second
  derivative, else x) are most nearly parallel wins: the contact already tangent. Where one curve
  has no tangent (a control spline through one point twice) the Hessian is singular, so the step
  moves the other parameter alone (`lone_step`) onto the closest point of its curve. A fit spline
  through `[p, a, b, c]` with `p` held on such a spline at `a` meets it at parameters 0 and 1/3; the
  first solve turned it along the collapsed spline's fallback at 1/3, and solved again the nearest
  sample pair (exactly on `a` at 0) won and was turned in its stead, moving the spline 0.24 mm,
  while the samples beside 1/3 stayed off `a` when refinement stopped on the singular Hessian.
  Tangent: `Form::CurvesMeet` along x and y plus `Form::CurvesAlong`.
  Distance: `Form::CurvesFoot` (second curve's point square to the first's tangent),
  `Form::CurvesGap` (along the first's normal at the value, on the starting side) and `CurvesAlong`.
  Three equations for two parameters either way. Where they share a point a tangent needs no
  parameter: two ellipses through one point are `Form::EllipsesTouch` (normals parallel, via
  `ellipse_touch_along`), a spline ending on an ellipse `Form::EllipseTouch` with its first leg
  (`Joints::pair_joint`). `Sketch::ellipse_gap` and `spline_gap` give the measured points of such a
  pair from the same `closest_pair` (`curve_pair_gap`).
- Equal lengths with a spline (`Form::SameLength` of `LengthOf::Line` or `Spline`) differentiate
  the Gauss-Legendre sum of the speed, five nodes per knot span (`length_nodes`), as
  `BSpline::length` sums it.
- An angle to an arc is `Form::Angle` on the radius from the centre to the joint, turned a right
  angle (counter-clockwise at the arc's start, clockwise at its end) through the target value. An
  angle to a spline sharing an end with a line is `Form::Angle` on the spline's first leg from that
  end (`System::leg`, the tangent direction of a clamped spline, fit splines' hidden control points
  included), with no turn.

## Ellipses (`solve/ellipse.rs`)

- The minor radius is a variable beside the circles' radii (`System::radii`, fixed when projected)
  and the centre to axis point a span, so an ellipse counts five degrees of freedom and an
  elliptical arc seven: its start and end are held on it by two implicit `Form::OnEllipse`, which
  is `b/2 (x²/a² + y²/b² − 1)` in the ellipse's frame, equal to the distance for a circle.
  `MajorRadius` is a `PointDistance` and `MinorRadius` a `Radius` on the minor radius.
- A line: `Form::EllipseTangent` holds the signed distance from the centre to the line at
  `sqrt(a²(n·u)² + b²(n·v)²)` plus its value on the starting side, so a `Distance` from a line to
  an ellipse is that form with the gap as value (`System::ellipse_line_gap`), needing no parameter.
  Sharing a point, a tangency is `Form::EllipseTouch` (line along the ellipse's tangent there). A
  circle or arc tangent at a shared point is `Form::EllipseTouchCircle` (the touch with the radius
  turned a right angle, one equation for either side).
- Elsewhere (circle or arc tangent sharing no point, point or circle at a distance) it takes a
  parameter (`System::ellipse_parameter_start`, evaluated by `EllipseHandle::at`, gradients via
  `push_point` and `push_tangent`). A point's distance is `Form::EllipseFoot` and
  `Form::EllipseDistance` (even at zero); a circle's `Form::EllipseOnCircle` (the point at the
  radius plus the value from the centre, side 1 and value 0 for a tangency) and
  `Form::EllipseAcrossRadius`. A point's parameter starts at `EllipseGeometry::closest_parameter`,
  a circle's at the stationary point of the distance from its centre whose gap to the circle is
  smallest (`touching_parameter`, slope sign changes over `STATIONARY_SAMPLES`, bisected).
- An angle between a line and an elliptical arc sharing an end is `Form::NormalAngle`: from the
  line to the ellipse's outward normal at the joint, turned a right angle as an arc's radius is
  (`Joints::arc_joint` takes elliptical arcs), so a chamfer by distance and angle holds on one.
- `Form::OnMinorAxis` (`OnMinorAxis { point, ellipse }`): the point's offset from the centre along
  the major axis is zero, so with a `Coincident` it holds the point at a minor axis end however the
  axis is turned.
- `Equal` between ellipses is `EqualLength` of the centre-to-axis spans and `EqualRadius` of the
  minor radii (`EllipseHandle::minor_circle`), only the latter when both share centre and axis
  point, so a split elliptical arc's pieces get no zero row.
- `Midpoint` on an elliptical arc is `Form::OnEllipse` and `Form::EllipseMiddle`: the major radius
  times the wrapped difference between the point's parameter (`atan2(y/b, x/a)`) and the start's
  plus half the counter-clockwise sweep, a single branch since the opposite point is half a turn
  away.

## Point targets (`solve/target.rs`)

- A target is a `TargetHandle`: a weighted sum of point handles (a point, a line's middle, the
  centre of corners and sides, with a hidden point per arc), a circle's centre plus its radius
  along a fixed direction (`Rim`, a quadrant, the radius through `push_radius`) or an ellipse
  turned to a fixed cosine and sine (`Turned`, an axis end, through `EllipseHandle::turned` and
  `push_point`).
- A crossing and the middle of an arc or elliptical arc have no closed form, so the constraint gets
  a hidden point of its own (`System::targets`: two variables allocated after the curve parameters,
  `Variable::Target` in the memo numbered on per hidden point, perturbed like geometry, owned by no
  entity) held by the forms defining it, owned by the constraint: on each curve (`Form::OnLine`, the
  circle form, `OnEllipse`, or `OnSpline` along x and y at a curve parameter of the constraint
  started at the closest point, `target_parameter_start`), or the forms `Midpoint` uses
  (`middle_forms`, shared). It starts at `Sketch::target_position`, so a solve keeps the crossing
  the drawing chose; two variables and two equations, it adds no freedom while the curves cross at
  an angle. Two lines sharing an end and not lying on one line (`Sketch::joint_of_crossing`) cross
  at that end, so their crossing is the shared point itself, with no hidden point: held on both
  lines, the hidden point let the solve lay the lines along one another with it at the far end of
  the shorter, a crossing `target_position` reads back as the shared end, so solved again the
  sketch moved by up to 16 µm.
- `HorizontalPoints` and `VerticalPoints` on a sketch point stay `Form::SameY` and `SameX`; on any
  other target they are `Form::Level` (`along · (point − target)`). `OnDirection` is
  `Form::OnDirection`: the offset from the target dotted with the line's unit direction (square)
  or its normal, the line's turn reaching its ends through `Direction::back_from_unit`. `Centroid`
  is `Form::Through` along x and y over its members at equal weights (`centroid_terms`): a point
  itself, a line as half of each end, an arc as a hidden point held at its middle by
  `middle_forms`; a tracked `PointTarget::Centroid` sums the same terms. An arc's middle is
  `Form::OnBisector` and `Form::ArcBulge` across its chord; when the chord has no length (ends
  coincident) both take the radius to the start turned a right angle instead (`ArcChord`), so the
  middle of an arc closed on itself is held on its circle opposite its start, as `middle_of` puts
  it, not wherever the drawn chord pointed. Their rows belong to their constraint, so degrees of
  freedom, redundancy and conflict diagnosis need nothing of their own. Hidden points are one per
  arc member or one per crossing or arc middle (`hidden_target_starts`).

## Constraint state

- Degrees of freedom and each entity's state come from the rank and null space of the Jacobian at
  the solution. A constraint adding no rank over older ones is redundant, naming what it duplicates.
- `Sketch::determines` (`determined.rs`) tells whether a new dimension's measurement is already
  held: on the settled geometry and its solution's dimension values, the dimension is added at its
  value (a parameter-driven one evaluated with the parameters the caller passes; unresolvable is
  not determined) and, without solving, each part holding its equations is linearised
  (`Solver::adds_rank_over_the_rest`): every other row is merged into a `sparse::Triangular` as the
  large-part analysis does (no null space), and the dimension is determined when none of its rows
  then adds rank, so its gradient lies in the other constraints' row space. A dimension bringing
  variables of its own (a curve parameter or hidden point, `System::parameters` and `targets`) adds
  rank through them: those columns are reached by no other row, so the rank its rows add beyond the
  rank of their own-variable columns (`own_variables_rank`) is what the measurement adds to the
  geometry, and the dimension is determined when that is zero. It takes the caller's `cancelled`,
  checked before building the system and by the solver per part (`SketchError::Cancelled`). Its
  work is linear in the sketch: on a 2,000-line zig-zag chain a length, an angle or the distance
  across the chain costs about 104,000 work units and 6 to 7 ms (system 2 ms, parts 0.6 ms, rank
  3 ms; `determined_tests.rs` bounds it at 60 units per line), so the app measures large sketches
  off the UI thread (`app-sketching.md`).
- Above `DENSE_LIMIT` the analysis (`sparse::Triangular`) merges the normalised rows, in
  constraint order, into an upper-triangular basis by Givens rotations, columns in minimum-degree
  order, so fill stays within the symbolic Cholesky structure and a closed chain analyses in
  near-linear work. A row adds rank when an entry above `RANK_TOLERANCE` reaches a column with no
  basis row. A variable is fixed when its null-space row (each free column set to one,
  back-substituted) stays within `sqrt(NULL_SPACE_TOLERANCE)`; a part with no free column is fixed
  throughout, a column reaching no free column fixed outright, the rest take one back-substitution
  per free column or one transposed solve per column, whichever is fewer. Dense and sparse analysis
  agree on the same parts, closed chains included.

## Conflict diagnosis (`diagnosis.rs`)

- A conflict is named only on evidence that its constraints cannot hold together, never because one
  solve from one start failed: constraints the solver merely cannot reach together from the drawn
  shape (a line that would have to fold back) are solved from where diagnosis reached, or
  `SketchError::Unsolvable` when it reached nowhere. The evidence is numerical, not a proof.
- The first candidate is the support of the failed solve's least-squares point (skipped when
  pressed against a collapse), probed from the drawn shape so that probe is also the verdict's
  descent from the drawing; when it holds, or there is none, QuickXplain-style divide and conquer
  over the part's constraints holding the newest one looks for one. Other probes solve the
  sub-parts from the closest known state; all remember each outcome by its equations and share
  one budget, `DIAGNOSIS_WORK` or, for a part of thousands of equations, `DIAGNOSIS_STEPS` steps of
  the part (`work_for`): a descent from the drawing takes about 70 steps however long the chain,
  and a budget of steps times equations that is fixed would grant a long one fewer than two
  descents need.
- A probe's failure only steers the search. The set found is trimmed, oldest first, of every
  constraint without which it still fails; each kept constraint comes with a witness, a solution of
  the set without it. A descent is conclusive when its unperturbed attempt ends at a least-squares
  minimum clearly above tolerance, or pressed against a collapse, and no retry converges. A minimum
  within `CLEAR_RESIDUAL` tolerances is clear too when a residual exceeds the tolerance at the
  smaller of the drawing's and the landing scale and survives the best linear step
  (`is_a_small_conflict`): contradictory rows leave it where only slow convergence would not. The
  set cannot hold when its own probe and every descent from the drawn shape (also with spline
  parameters mid-range and held) and from the closest witnesses are conclusive; any descent that
  converges means it holds (remembered, the search reruns); otherwise inconclusive.
- Trimming tries a step before a descent (`witness.rs`): the failing part is linearised and
  factored once at its probe's least-squares end (`sparse::Triangular` over the normalised rows,
  semi-normal equations, `Triangular::normal_solution`). A constraint's witness is that point moved
  through the pseudo-inverse columns of its own rows, weighted so the linearisation of the rest
  holds and otherwise shortest; chord steps with fresh residuals follow (at most `CHORD_STEPS`,
  each halving what the rest leaves) until every part of the rest holds within its tolerance. A
  constraint whose step does not get there falls back to a descent, and dropping one factors the
  smaller set again. The factorisation costs one step and each solve through it
  `1/SOLVES_PER_STEP`; a solve is as long as the part, so stepping every constraint costs work
  quadratic in the conflict's size.
- So a witness is first moved from the last one (`Factored::transferred`): the strain the previous
  witness left on its own constraint is shifted onto the next, solving only the variables of the
  two constraints (then 1, 2, 4 and 8 hops further through the rest's equations, up to a quarter
  of the part) and the rest's equations touching them by Gauss-Newton (at most `TRANSFER_STEPS`,
  each halving what they leave), everything else held where it was. A witness serves as the start
  (`Strained`) only when every equation of the part but its constraint's holds as a part of its
  own (the smallest scale, so the strictest tolerance) and the part's spans are clear of a
  collapse at the part's own scale (the largest, so the strictest), so the moved witness need only
  check what it moved. A transfer may spend no more than the step it replaces (its constraint's
  rows times a solve), else the step is taken. Along a chain each transfer moves one joint: a
  300-line chain trims in about 3,600 units against 27,000 by steps (a normal-suite test bounds it
  at 20 per line, and checks every witness holds the rest), 1,000 lines in about 12,000 against
  285,000.
- The verdict's descents settle in a few Newton steps: from the drawing of a 300-line chain about
  46,000 units for all three attempts, against 192,000 by line search alone. A 300-line chain is
  diagnosed in about 103,000 units (the support's descent from the drawing 46,000, trimming 3,600,
  the closest witness's descent 53,000), a 1,000-line chain in about 456,000, so both are named
  within the budget, as is a chain of 2,000 lines, in under 5 seconds of the test build (ignored
  stress tests in `diagnosis_tests.rs`, run by the nightly job).
- Only a set judged unable to hold is reported, minimal by its witnesses; recompute reports it as
  the feature's error with `FeatureError.constraints` and `FixTarget::Constraint`.
- Every failed part is diagnosed on its own budget, newest first, up to `DIAGNOSED_PARTS` (the rest
  are `Unsolvable`). Two or more reports are `SketchError::Several`; recompute merges them into one
  `FeatureError`.
- When the search ends with no such set (or the budget is spent) and the part holds after all (a
  probe of all its equations, else one more descent of the whole part from the closest known state,
  converges), that solution is the part's (`diagnosis::Found`): the solve succeeds when every
  failed part found one, and the memo keeps it under the drawn start so the next solve starts there.
  A part that found one is never reported.
- A failure with neither is `SketchError::Unsolvable` with the part's curves, free points and
  newest constraint; recompute words it as that geometry not solving from its current shape.

## SolveMemo (`memo.rs`)

- `Sketch::solve_from` takes the previous solve's `SolveMemo` (recompute passes the feature's last
  good `SketchResult::memo`). Each part is keyed by its entities, constraints, dimension values,
  starting values and own scale, and remembered under both starting and solved values, so an
  untouched part starts from its old solution and reuses its rank analysis once its solved values
  match exactly, however the rest of the sketch grew or moved. The memo also holds the sketch's
  fixed values (projected geometry) once and is recalled only under the same ones.
- An outcome lines up with its key's variables in order, so recalling maps nothing by name; a part
  whose equations or variables differ from its key's is analysed afresh.
