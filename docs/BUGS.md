# caditor bugs

Wrong results, silent losses and refusals of shapes and operations that should work today, each with
its reproduction or pinning test where one exists.

Entries are tagged and ordered as `ROADMAP.md` describes.

## Kernel

- [high · hard] Booleans between the fixture solids in random placements all succeed on the survey's
  seed (`boolean::tests::random_placements_of_every_fixture`, ignored), and the failures other seeds
  (`Random::new(n)`, 7 to 19, 48, 52, 57, 76, 79, 82, 85, 160, 161, 163, 178, 214, 255, 291, 325,
  403, 405, 432, 486, 632, 724, 767, 1115, 1135, 1136, 1214, 1225, 1272, 1344, 1383, 1398, 1402,
  1483, 1827, 1963, 2008, 2844 and 3717) gave are pinned by tests and combine. With the fixes for
  1827 and 2008, the survey's own seed 2, seeds 20 to 259 and seeds 1445 to 2500 all combined but
  1963, and none hung; 1963 (a sphere lying along a torus's inner equator 1.3e-5 off its axis,
  `a_sphere_lying_along_a_torus_inner_equator_slightly_off_its_axis_combines`) combines since; on
  that fix seeds 2, 21, 1398, 1483 and 1962 to 1965 were run again and all combine, the rest of
  those ranges not. Seeds 260 to 1114 all combined when last surveyed,
  those from 61 to 985 before an earlier marching change and all of them before the fixes for 1398
  and 1483, and seeds 1115 to 1444 combined with those two fixes, and neither range was run again.
  Seeds 2501 to 4000 all combined but 2844 and 3717, none hung and no boolean took over 5 s
  but 3717's failing union. 2844 (two cylinders whose bottom rims cross within the resolution on
  the line where both bottoms meet, `Invalid` in every operation,
  `cylinders_whose_bottom_rims_cross_within_the_resolution_on_both_bottoms_combine`) and 3717 (a
  hollow cuboid's void corner 8.2e-7 inside a face of a turned copy, its tip left in the union as
  two faces enclosing no volume,
  `hollow_cuboids_whose_void_corner_lies_within_the_resolution_of_the_others_face_combine`)
  combine since. On both fixes seeds 2, 21, 1398, 1483, 1962 to 1965, 2844, 3717 and 2501 to 2600
  were run again and all combine, as did 2501 to 2700 on the first; the rest of 2501 to 4000 not.
  Seeds 4001 to 4199, 4376 to 4573, 4751 to 4949 and 5126 to 5324 were surveyed (the rest of 4001
  to 5500 below): all combined but 4092 and 4879, none hung and no
  boolean took over 5 s. 4092 (a sphere lying along a torus's inner equator 1.9e-6 off its axis,
  `Intersection` (`Unfollowable`) in every operation, the lens's ends turning back in hairpins
  6.4e-7 across, `a_sphere_lying_along_a_torus_inner_equator_a_resolution_off_its_axis_combines`)
  combines since; the same placement with the offset scaled down to 0.5 (an in-plane offset under
  1e-6, a lens shallower than the resolution) still fails `Split` in every operation, from 0.75 up
  to 8 it combines. 4879 (a hollow cuboid's edge skimming 6.7e-7 above an extruded spline's bottom
  edge near their corners, `Ambiguous` in every operation on a triangle of the bottom 1.3e-6
  across) now combines in union and intersection, and its difference is refused as
  `NonManifold` (pinned by
  `a_hollow_cuboid_edge_skimming_an_extruded_spline_bottom_combines_or_is_refused_as_an_edge_contact`):
  what is left of the spline under the cuboid's edge is a layer at most 6.7e-7 thick, so the two
  sides meet only along that edge at the resolution, and the cuboid's edge, lying within the
  resolution of the bottom, cuts it there while both sides of the cut are kept. Combining it would
  take dropping that cut where both sides of it are kept and the other operand's two faces meet
  along it, and a body whose face passes under one of its own edges within the resolution. On
  both fixes seeds 2, 2844, 3717, 4092 and 4879 were run again (4879 failing only that
  difference); the other surveyed seeds not.
  Seeds 4200 to 4330, 4341 to 4367, 4574 to 4600, 4625 to 4651, 4676 to 4703, 4716 to 4743, 4950
  to 5080, 5091 to 5117, 5325 to 5351, 5376 to 5402, 5426 to 5452 and 5466 to 5492 were surveyed
  since: all combined but 4207, none hung and no boolean took over 5 s. 4207 (a cylinder whose bottom cap's plane passes 9.6e-7 from a cone's apex, `NonManifold`
  in the union, its intersection `Empty` and its difference the whole cone though the cone's wall
  passes 0.56 inside the cylinder,
  `a_cylinder_cap_passing_a_resolution_from_a_cone_apex_combines`) combines since, as does a block
  face passing as near a cone's apex at other tilts, either operand first
  (`a_block_face_passing_within_the_resolution_of_a_cone_apex_combines`). On that fix seeds 2, 21,
  1398, 1483, 1962 to 1965, 2844, 3717, 4092, 4207 and 4879 were run again and all combine, 4879
  failing only its refused difference; the other surveyed seeds not.
  Seeds 4331 to 4340, 4368 to 4375, 4601 to 4624, 4652 to 4675, 4704 to 4715, 4744 to 4750, 5081
  to 5090, 5118 to 5125, 5352 to 5375, 5403 to 5425, 5453 to 5465, 5493 to 5500 and 5501 to 6835
  were surveyed with the fix for 5838 (so every seed up to 6835 has been surveyed): all combined
  but 6797, none hung and no boolean took over 5 s (the slowest 1.6 s). 5838 (a torus dipping
  3.1e-4 under an extruded spline's bottom edge over 0.072, `Split` in every operation on the
  spline's flat side, `a_torus_dipping_under_an_extruded_spline_bottom_edge_combines`) combines
  since: a marching step leapt the stretch of the section outside the side face's patch. On that
  fix seeds 2, 21, 1398, 1483, 1962 to 1965, 2844, 3717, 4092, 4207, 4879 and 5838 were run again
  and all combine, 4879 failing only its refused difference. 6797 still fails `Open` in every
  operation, and failed the same before that fix: a frustum (`frustum(4.0, 2.0, 5.0)`) and a torus
  (`torus(6.0, 2.0)`) turned about (0.8090110112205466, 0.06655389964680736,
  -0.527159869091713) by 0.2670074279073364 and moved by (-3.471080043966837,
  -0.1605561313804138, 1.1791300432414547). The frustum's bottom rim lies inside the torus but
  for 0.02 radians round (3.495, 1.946, 0) to (3.454, 2.017, 0), where it rises at most 3.1e-5
  out of it; the torus's section with the frustum's wall runs that far above the rim there,
  leaving on the wall a sliver 0.08 long and at most 3e-5 high between the rim piece and the
  section piece joining the same two vertices, and the result does not close beside it (site on
  both operands' face 0 at (3.4747, 1.9815, 3.1e-5)). Seeds beyond 6835 are unsurveyed.
  Tori that nearly coincide are surveyed only down to turns of 1e-5 radians: a torus and its
  copy turned 1e-4 about nine chosen axes, X and Y, and 1e-5 about six more,
  combine (the four `a_torus_and_its_copy_turned_…_combine` tests), as
  they do about all ten axes `Random::new(7)` draws (components in -1 to 1) at 1e-4 and the next
  ten at 1e-5. At 1e-6, seven of the ten axes `Random::new(11)` draws fail (`Split`, `Open`), and
  the other three combine into wrong volumes: their union plus intersection falls 4.6e-5 to 6.8e-5
  short of both tori, the union ending about 1e-7 beyond one torus where the difference says 3e-5,
  which the turned tori test's bound (1e-6 of a torus) does not see. Sines there stay below
  `STOP_SINE` nearly everywhere, so most sections are never seeded (`TOUCH_SINE`); three of the
  seven (the second, third and seventh axes) combined into such wrong volumes before branches
  stalling far from a touch marched on to `FAR_STOP_SINE`, and now fail `Split` beside the
  u seam on the inner equator, at (4, 0, ±1e-6).
  A torus and its copy shifted 1e-5 along X or Y combine
  (`a_torus_and_its_copy_shifted_a_hundred_thousandth_along_x_combine_exactly`, `_along_y_combine`),
  as they do along Z and along all three axes at once, and along Y by 3e-5 and 1e-3; by 2e-5 along Y
  they are `Split` in every operation at (-0.083, 5.9994, 2), on the top circle. Shifts of 1e-4 and
  3e-6 along Y did not finish all three operations within a minute, so are unjudged.
  Lowering `STOP_SINE` itself to 1e-7 or 1e-8 fails
  the X shift again (`Invalid`: an edge used twice at one place in a face's domain) or a 1e-5 turn
  (`Split`), and polishing near-tangent contacts on one surface by the other's signed distance
  changed none of these.
- [medium · hard] Near-tangent booleans can turn on the last bit of a result. The kernel and the
  geometry crate now take their maths from `libm`, so Linux and Windows agree bit for bit, but a
  plug 2e-6 off its bore's axis at 45 degrees and 3e-6 wider still fails as `Open` at the plate's
  start face in the intersection (it combined with the C library's results moved one ulp up or at
  random), and the turned tori tests (`a_torus_and_its_turned_copies_combine`)
  fail `Open` with every result moved one ulp up or down, so such tori still turn on the last
  bit. The combine tests of a failing place cut a plug 1.5e-6 off at 112.5 degrees and 1e-6 wider
  from the plate, its wall 5e-7 inside the bore's over a wide arc on the near side (`Split` at the
  plate's start face), whose outcome survived every result moved one ulp up, down or at random; the
  plug they used before (8.03e-6 off, 7.76e-6 wider, its rim dipping 2.7e-7 through the bore's wall)
  combines now that such a dip is two crossings. Plugs 8e-6 to 2e-5 off with their wall dipping
  2.7e-7 to 9e-7 inside the bore's failed `Split` in every operation at 9.6 to 80 degrees; they now
  combine, but at 45 degrees their intersection is `NonManifold` at mid-height, as it already was for
  plugs 5e-6 off at every angle and for walls just clear of the bore's. A
  combine failing `NonManifold` names no place, whatever the reason, since
  `CombineCause::Edgewise` drops the kernel's `BooleanSite`.
- [medium · hard] Shell refuses, at large thicknesses, three roof corners whose hollow changes
  shape, and comes out slightly off the hand-offset hollow on one of them before refusing it. Three
  gables crossing at one point (10 wide, ridges 9 high at (5, 5), shoulders 6, 5 and 4, the second
  and third turned 60 degrees either way about the ridge point) shell up to 2.9, but from about 2.4
  the hand-offset hollow gains a sliver of the gentlest gable's roof and wall between the two
  steeper gables (their valley then starts at that wall, 1.3 long to the middle gable's eave at 3),
  which the shell never makes: the shelled volume falls short of the hand offset's (by 0.0006 at
  2.5, 0.008 at 2.7, 0.03 at 2.9, within the test's tolerance), and from about 2.95 the valley is
  taken to shrink to nothing, refused as `EdgeCollapses`. A cross gable whose ridge meets the main
  ridge at its height and ends just past it (main gable 10 wide along y, shoulder 6, ridge 9; cross
  gable shoulder 5, ridge 9, from x = 3 to 15) shells up to 1.67, its stub an island on the back
  roof inside, but from 1.68 the stub sinks wholly under the main roof inside: its end and its two
  roofs would have to leave the hollow together, closing to a point beyond a split corner, which
  `collapse.rs` never does, so its valley is named as shrinking to nothing. A cross gable ending
  inside the main roof with its ridge just below the main ridge's height (main gable shoulder 5,
  ridge 9; cross gable shoulder 6, ridge 8.9, from x = 3 to 15) shells up to 1.99, its ridge running
  on through the main ridge past 0.8 with the back roof's hole bridged (`shell/pinch/bridge.rs`),
  but from 2 its end lies past the main ridge inside: the end face crosses over to the front roof
  and the hole closes, the stub's roofs joining the cross roofs, which no seam does, so it is
  refused as `Walls` naming the roofs up to 2.2 and as `EdgeCollapses` beyond, where the stub sinks
  wholly under the back roof
  (`a_cross_gable_ending_inside_the_main_roof_below_its_ridge_never_shells_into_crossing_walls`).
  The limits left beside them, more than `MAX_SPLIT_FACES` (64) faces, a cycle no reading fits, more
  than `MOST_CHORDS` (10) chords between faces of one plane and more than `MOST_READINGS` (16)
  groupings of its planes, no plausible part has been found to reach yet.
- [medium · hard] An edge ending at a corner earlier fillets made is refused, or meets them along a
  crease, where no ball rolls on along the seam between them (`blend/seam.rs`). A chamfer of a
  boss's upright whose foot an earlier fillet rounded runs down the seam only with equal distances
  on its faces: a two-distance or angled chamfer leaving unequal ones is `UnsupportedEnd` at its
  foot, the refusal naming the earlier blend and saying to move the feature above it
  (`an_upright_of_a_boss_whose_foot_was_rounded_is_refused_an_uneven_chamfer_at_its_foot`,
  `an_upright_rising_from_a_foot_an_earlier_blend_rounded_names_it_and_says_to_move_above_it`),
  since no ball has those feet; and a leaning upright's equal chamfer folds off its flat where it
  starts down (19 degrees at a 30 degree lean and 3 mm), the ball's feet leaving the flat's foot
  lines along the fills' curvature rather than along the edge (a family of chords leaving along the
  edge, a ball whose radius changes, would meet it flat). A fillet larger than convex earlier
  fillets (3 mm uprights under 2 mm top fillets) has no ball between them and meets them along their
  intersection (`out_through_blends`). Leaning uprights roll on only where both feet reach the
  earlier fillets in one section and the sections settle along the chord
  (`past_the_rolled_range_a_leaning_upright_keeps_the_crease_or_is_refused_in_words`): a box
  widening upwards by 28 degrees or a boss overhanging by 30 keeps the crease, the chord grazing the
  sections near the vertex (a spine leaving along the edge would fit), and a chamfer there is
  `UnsupportedEnd` at the foot
  (`past_the_run_down_range_a_chamfer_at_a_rounded_foot_is_refused_at_the_foot`); an upright leaning
  in one face only (a prism with one drafted side) meets top fillets whose tangent lines reach it at
  two heights, and is refused as `Smooth` naming the seam, which the chain follows into; a pocket
  widening so far that its rim is thinner than a quarter of the fillet's reach is `UnsupportedEnd`,
  the sunk tool having no room and the crease no end; and an upright in a lofted chain still falls
  back to the crease or the refusal.
- [low · medium] Fillets of neighbouring uprights whose feet cross near the narrow top of a steeply
  tapered boss meet along a crease instead of being refused: a 40 by 30 boss tapered 30 degrees
  over 20 mm on a plate, its four uprights filleted 5 mm, leaves two creased edges between the
  fillets where the 6.9 mm end faces reach the top (with or without its foot rounded first), where
  `feet_that_cross_on_the_side_of_a_box_are_refused` refuses an upright box.
- [low · medium] Edge references now carry a placement-independent rank (`naming/rank.rs`), but
  names still number same-named edges by world-axis grid order: one feature rounding two edges of
  one group can swap its fillet faces' names when that order flips, the lit-edge highlighting
  (`resolve_named`) goes by name alone, and blend-made planes built with `Plane::new` take their
  frame's x axis from the world, so a turn can still reorder their edges unless they are pieces of
  one split edge. Renaming cannot be migrated (the number is hashed into stored names and blend
  faces are named from it, `kernel-naming.md`); a fix carries the rank further rather than
  renumbering. Unreproduced in a real model.
- [low · hard] The top rim of a tapered box whose slanted corner edges were filleted exactly as
  large as the rim fillet (within about 1e-4 mm of it) is refused as `TooLarge`, where an upright
  box rounds it and each corner becomes a point of the top face
  (`a_rim_fillet_as_large_as_the_corners_of_a_box_widening_upwards_is_too_large`). The ball then
  pivots about one point of the leaning corner's axis, so its top contact stands still round the
  corner: the lofted tool's chord would have to end at that point, which the loft cannot build (a
  zero-length row piece), and the ball centre's path turns a corner there with no axis for
  `fanned_bend` to fan the sections about. Rounding it needs a tool and fillet face with a pole row
  at the corner, as the seam's rolled face has (`blend/seam.rs`).
- [low · hard] A traced silhouette in `hidden_lines` still misses a closed loop the search between
  the grid's nodes passes by (`hidden_lines/small_loops.rs`): a second loop in one cell, one in or
  next to a cell a contour crosses, one on a spline face of more than `MAX_BOUNDED_SPANS` spans or
  past the `MAX_SEARCH_POINTS` and `MAX_FOUND` budgets, and on a revolution whose profile is not a
  B-spline one between two rows where `n·d` shows no turn at them. A contour folding across a
  bounding edge between two samples is cut only where the slopes at both samples show the turn
  (`turning_points`), not where two folds share the gap.
- [low · hard] A pocket's corners chamfered 2 mm with only one of its rim edges still jump in volume
  when the walls are used up exactly: widths just over 4 mm lead back to 956.64 mm³ of a 10 mm
  block, the 4 mm pocket keeps 954.02, since there the far ends of the bevelled diagonals meet the
  next diagonals at a right angle instead of the next sliver's rim (`pocket_of_width`; the 4 mm
  case is "one rim edge and the corners" in
  `fills_using_up_a_pocket_s_walls_carry_its_rim_onto_the_corner_bevels`). With every rim edge
  chosen the step is only the four mitred corners, which is geometric.

## Sketch solver

- [low · hard] An open centripetal fit spline through three coincident points and a fourth, held a
  distance from a line, still moves by up to 1e-4 mm when solved again from its own result for
  about one rounding in fifty of its inputs by up to three ulps
  (`a_spline_with_three_of_four_points_coincident_stays_within_a_micrometre_however_its_inputs_round`
  holds it within a micrometre over 64 roundings). The spline is a straight segment, the dimension
  sets the line parallel to it and every point of it is a stationary point of the distance. The
  hidden controls beside the coincident points weigh about 1e-3 in their interpolation rows, so the
  end tangent there is known only to about 1e-6 rad: the first solve holds the contact at that end
  with the line parallel to it, the far end comes nearer by up to `DISTANCE_SETTLING` of the value,
  which the re-measurement accepts, and the second solve starts its contact there. In the worst
  cases the first solve also stops with the interpolation rows at the tolerance (1.5e-10), which
  leaves the solved curve 1e-7 mm from the drawn one.
- [low · hard] An open evenly spaced fit spline through `[p, a, b, c]`, `p` held on a control
  spline of one point twice (`[a, a]`) so that it lands on `a`, and the fit spline tangent to that
  collapsed spline, moves by 0.24 mm when solved again from its own result (seed 169038 of
  `a_solved_sketch_does_not_move_when_solved_again` and of
  `a_solved_sketch_of_splines_of_chosen_degrees_does_not_move_when_solved_again`, the first failure
  of either up to 255,651 cases, so `CADITOR_CASES` stays under it). The fit spline passes through
  `a` twice, at parameters 0 and 1/3: the first solve's contact starts near 1/3 and turns the
  spline's tangent there along the collapsed spline's fallback direction, while solved again the
  sample pairs at 0 lie exactly on `a` and win, and the tangent there was never turned. Starting at
  the already-tangent contact takes candidates from every local minimum of the sample pairs, not
  only the nearest, and a pair refinement that moves one parameter alone where the other curve has
  no tangent (`closest_pair` stops on the singular Hessian).

## STEP import

- [high · hard] A body whose faces meet only within the file's declared precision (CATIA and
  Autodesk exports whose tangent fillet splines sit micrometres apart) is bent where it can be
  (`step-read.md`, "Bent faces") and otherwise imports as flat facets. On a CATIA V5 export of 11
  bodies at 0.01 mm, bending makes one of the seven loose bodies exact. Two bend every side but
  leave one traced edge off its face at validation (3.6e-6 and 8.2e-5 mm); one fails tracing an
  end-to-end join of two fillets slanted on both (2.6e-3 rad apart); one has a side that is a pole
  or seam; one bends a face whose boundary then crosses itself in uv. In the VZ330 assembly 46
  bodies import as facets. The bent build refuses them for these reasons:
  - 15 have a corner of faces with no common point within the resolution, which turning a round
    face there into a spline does not mend. "Part 9 (1)" to "Part 14 (1)" and "Upper bracket" miss
    a spline they lie on no line of by 1.4e-5 to 3.7e-5 mm, where a plane, a corner cylinder and
    two spline fillets all meet tangentially; three Raspberry Pi connectors and "powerswitch
    bracket" with its mirror miss their faces by 1.2e-4 to 5e-4 mm; "Component25", "goliath heatsink
    fan duct (1)" and "Goliath long duct" by 5e-4 to 1.2e-3 mm.
  - 12: 10 of the "Body6" to "Body67" and "Blades (1)" splines have a target that jumps along a
    side (up to 0.0035 mm) or a corner off the face it bends onto, and "CPAP duct 18mm (1)" and
    "CPAP duct 15mm" refit a side that falls short of its targets by 3.8e-7 and 2.3e-7 mm.
  - 7 keep a traced edge that misses its vertex, tracing having failed across a near tangency:
    "Bed bearing + screw mount one piece Vz330 v5" (0.0081 mm), "gantry bottom (1)" and its copy
    (0.006 mm), "PulleyMountRightTop (1)" (0.0021 mm), "Rear sliding mount CPAP 15mm" (2.7e-4 mm),
    "back plate (1)" (9.8e-6 mm). "mount for AWD" has four planes at a corner with no common point,
    held 4e-7 mm off each, so their lines miss it by 1.4e-6 mm.
  - 6 ("front handle1", "front handle2", "X motor mount part B (top)" and its mirror, "User
    Library-USB - C", "Rear sliding mount CPAP 18mm") bend a side farther than the precision. In
    "front handle1" an edge 0.0099 mm off a spline line, inside the precision, is taken as running
    along it, and a vertex then lies 0.01 mm off that side; asking lines to fit within half the
    precision only moves the refusal to a corner off the face it bends onto.
  - 3 ("Body1" of 3.76 mm³, "mount_plate v1", "DIN Rail Bracket Heat Insert Version v1") bend and
    trace every edge but leave a face whose boundary crosses itself when meshed. In "Body1" a plane
    strip 0.01 mm wide between a cylinder and a fillet ends in crescents, where a torus's circle and
    a bent spline side leave a corner tangent to each other, and the boundary crosses itself at the
    tip there and on seven other faces; "mount_plate v1" fails so on a cylinder in the extended
    build too, unbent.
  - "Micro Switch" and its copy settle the two vertices of each of four edges onto one point;
    merging them (`step-read.md`) leaves a face whose boundary encloses no area, which would have
    to be left out with them. "Lead Screw lower bracket" has two edges overlapping along a side.
- [medium · hard] The VZ330 assembly (an Autodesk export at 0.01 mm, 3,982 copies of 1,204
  bodies) imports every body, but "front handle1", "Component25", "Lead Screw lower bracket" and
  "goliath heatsink fan duct (1)" only as flat facets; each needs the bent build (entry above) to
  hold where the exact build cannot. Reproduce by reading the file with `STEP_CORPUS` in release
  (about 90 s).
  - "front handle1": the exact build leaves a vertex 0.00003 mm off its edge where faces meet
    tangentially further apart than the resolution; bending would move a face past the precision.
  - "Component25" (a thread): the exact build leaves a vertex 0.00008 mm off a helical edge it
    cannot follow; bent, a corner lies 0.0005 mm off the faces bent to meet it.
  - "Lead Screw lower bracket": a triangular spline corner patch 0.003 mm across, one side a pole,
    meets the large spline beside it nearly tangentially along a circle edge. Settling slides the
    circle's two vertices 0.00037 and 0.0003 mm along that tangency, to 0.0001 mm apart, and the
    trace between them fails; extended, the 0.057 mm edge of a thin strip beside it is traced 0.34
    mm long, zigzagging, and its pcurve needs more than 65,536 samples; bent, two of the patch's
    edges overlap along one side.
  - "goliath heatsink fan duct (1)": a spline and a cylinder 2e-4 rad from tangent lie 2.7e-6 mm
    apart where they meet a plane, so that corner settles 1.4e-6 mm off both, beyond the
    0.75e-6 mm the trace of its plane edge pins an end within, and the edge ends 1.0e-6 mm short;
    bent, three splines at another corner have no common point within 0.0006 mm.
- [low · hard] A face whose surface cannot be read is left out (`step-read.md`, "Unreadable
  faces"), but from the outer shell that turns the whole body into flat facets, since the kernel
  holds only closed solids, and a lost face with holes is not closed at all; an edge whose curve
  cannot be read still loses the whole body.

## Interface

- [medium · easy] At 200% with the Spur gear panel at 240 points editing a gear, the description
  shown in the prompt's band ("Editing Gear 2", `ViewportState::paint_keyboard_description`) is
  laid out at the width of the narrow band beside the view cube (`top_band`) and breaks inside
  words, one letter per line, down the middle of the view. It should wrap at word boundaries as
  the prompt now does (`canvas_guidance::prompt_place`).

## Viewer

- [low · medium · blocked by: wgpu's GL backend] On GL and other devices without texture view
  formats the multisample resolve still averages in gamma space. A resolve of its own (a pass
  reading the samples through a `texture_multisampled_2d` and averaging them in linear light) was
  tried: it matches the view-format resolve on Vulkan, but wgpu 30's GL backend binds a
  multisampled texture as `TEXTURE_2D` (`gles::Texture::get_info_from_desc` never chooses
  `TEXTURE_2D_MULTISAMPLE`), so every sample reads as zero there and the frame comes out black. It
  needs that fixed in wgpu, or a GL-only blit resolve into an sRGB texture.
