# caditor bugs

Wrong results, silent losses and refusals of shapes and operations that should work today, each with
its reproduction or pinning test where one exists.

Entries are tagged and ordered as `ROADMAP.md` describes.

## Kernel

- [high · medium] A sketch on a face whose edge lies on a sketch circle, with a line crossing that
  circle, gets wrong regions from `CutProfile` (`profile/cut.rs`): the plain profile is right (a
  ring of radii 77.2 and 60.6 crossed by the line x = -67.6 gives the 483.5 mm² piece left of the
  line, 6,702.8 for the rest of the ring and the disc), but with the face's outer edge as a cutter
  `offered` adds a region the whole disc's area (18,723.4) whose holder is the piece left of the
  line or the rest of the ring, and with the edge an exact circle, or 1e-7 inside it, drops the rest
  of the ring altogether; an edge split into two arcs keeps every real region and still adds the
  whole disc. The bogus region bounds a cutter, so `is_cut` holds and the sketch's display and
  choice take the cut regions (`offered_cut` in `recompute.rs`, `solid::display_pieces`): drawing a
  line across the flange of a turned part left the piece beside it untinted and unpickable, so
  Extrude and Measure can take the wrong area. Overlapping co-circular pieces merge keeping the
  sketch's (`kernel-profile.md`), so the cutter's pieces should vanish there; it seems that the
  rebuild after pruning the line's dangling ends drops the cutter's cuts at the crossings and leaves
  it a whole circle. Done when a `cut_tests.rs` case of that ring, line and coincident cutter
  (exact, 1e-7 inside and as two arcs) offers exactly the plain regions and `is_cut` is false
  (architect).
- [high · hard] Booleans between the fixture solids in random placements all succeed on the survey's
  seed (`boolean::tests::random_placements_of_every_fixture`, ignored), and the failures other seeds
  (`Random::new(n)`, 7 to 19, 48, 52, 57, 76, 79, 82, 85, 160, 161, 163, 178, 214, 255, 291, 325,
  403, 405, 432, 486, 632, 724, 767, 1115, 1135, 1136, 1214, 1225, 1272, 1344, 1383, 1398, 1402,
  1483, 1827 and 2008) gave are pinned by tests and combine. With the fixes for 1827 and 2008, the
  survey's own seed 2, seeds 20 to 259 and seeds 1445 to 2500 all combine but 1963, and none
  hangs; seeds 260 to 1114 all combined when last surveyed, those from 61 to 985 before an
  earlier marching change and all of them before the fixes for 1398 and 1483, and seeds 1115 to
  1444 combined with those two fixes, and neither range was run again. Seeds beyond 2500 are
  unsurveyed. Seed 1963 fails `Unfollowable` in every operation: a sphere of radius 4 and a torus
  (6, 2) turned 2.6184948483327046 radians about (0.8850402778235873, 0.5468644663968192,
  -0.568044893273137) and moved by (-2.855303481999147e-5, -7.514472743545222e-5,
  -3.223061658147419e-5). The sphere lies along the torus's inner equator, of the same radius, all
  round, its centre 8.6e-5 along the torus's axis and 1.3e-5 across it, so the surfaces overlap by
  at most 1.3e-5 in a lens about 0.006 wide along half the equator, too far off coaxial for
  `coaxial.rs`. A section seeded at one end of the lens, 90 degrees round the equator from its
  deepest point, where the normals turn parallel, collapses on its first step (6.5e-9) with no
  boundary ahead.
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
- [medium · hard] Shell cannot split a corner whose offsets do not meet when its convex and concave
  edges alternate (two ridges of different slopes crossing) or one convex edge meets concave ones (a
  cavity whose ridge runs over its inside corner): the offset there joins faces the body keeps
  apart, or runs an edge between another pair of faces, which splitting the corner into several
  cannot give. Corners of more than `MAX_SPLIT_FACES` (24) faces are not split either. All are
  refused as `Corner` (`shell::tests::a_corner_where_ridges_and_valleys_alternate_is_named`,
  `a_cavity_whose_ridge_runs_over_its_inside_corner_is_named`). In the cavity, roofs sloping 3/5
  and 3/7 put the offset ridge 0.076 of the thickness to the front of the wall below it, so the
  ridge runs on straight past the corner and that wall's top edge now meets the back roof: the
  edge between the front roof and the wall has to become a ridge piece plus a new edge between the
  wall and the back roof. A mirrored `ConvexButFold` (concave but one convex edge, residual signs
  flipped) was tried and finds no triangulation of that cycle, as expected. Between the crossing
  ridges, the lower one stops short on the higher roof, and the two faces of that roof's plane
  that the lower roof kept apart (touching only at the vertex) become one face. Both need the
  corner rebuilt from the arrangement of its offset planes under its own union and intersection
  formula (convex edges intersect, concave ones unite), with an edge allowed to change its pair of
  faces and faces of one plane allowed to merge; the plan builds one face per original face.
- [low · hard] A pocket a little wider than twice a chamfer's size keeps a sliver of each wall, and
  chamfering its twelve edges bevels only the sliver's rim: the top's edges along the corner bevels
  stay sharp, so the result jumps when the walls are used up exactly (a 4.01 mm pocket chamfered
  2 mm keeps 975.8 mm³ of a 10 mm block, the 4 mm pocket 942.7,
  `fills_using_up_a_pocket_s_walls_carry_its_rim_onto_the_corner_bevels`); the rim would be carried
  onto those edges too, as `carried_onto_bevels` does when the walls are gone. Filleted, the rim's
  tangent chain runs on round the corner fills, so the result follows the width (944.6 against
  944.9).
- [medium · hard] An edge ending at a corner earlier fillets made meets them along a crease, or is
  refused. The uprights of a 40×30×20 box whose top edges were filleted 2 mm take any fillet or
  chamfer, but only a 2 mm fillet ends in a smooth ball corner (`corner::after_blends`); a 1 mm one
  meets the top fillets along their intersection, a crease of about 50° where the three faces meet
  (`out_through_blends`), where other modellers roll the ball on along the seam between the top
  fillets (a pipe surface pinched to a point at the top face; the seam is smooth there, so
  `blend_chain` never follows it and the lofted path cannot end on it). The seam, the two
  cylinders' intersection in the bisecting plane, leaves the upright's top vertex along the
  upright (so the chain would continue tangentially) and turns from 90° there to tangent at the
  top face; the missing pieces are a sharpness test that does not judge the seam by its smooth end
  and a lofted run whose sections narrow to nothing at its end. A pocket's corners over its
  rounded floor likewise crease at any size but the floor's radius, where they end in a concave
  ball corner (`a_pocket_s_corners_filleted_as_its_floor_was_end_in_the_ball_corners_of_a_pocket_filleted_at_once`).
  The upright of a boss whose foot an earlier fillet rounded is still `UnsupportedEnd` at
  its foot, the refusal naming the earlier blend and saying to move the feature above it
  (`an_upright_of_a_boss_whose_foot_was_rounded_is_refused_at_its_foot`,
  `an_upright_rising_from_a_foot_an_earlier_blend_rounded_names_it_and_says_to_move_above_it`):
  the foot's fills meet in a concave seam under a convex edge, and extending the edge's tool
  down would cut into the plate.
- [medium · hard] The top rim of a box tapered to widen upwards, whose slanted corner edges were
  filleted barely larger than the rim fillet, is refused as `TooLarge`: under a 2 mm rim fillet a
  40×40×30 box tapered -4° needs corners of 2.5 mm (2.4 mm is refused), at -8° 2.7 mm (2.5 mm is
  refused), at -2° 2.4 mm (2.2 mm is refused)
  (`a_rim_fillet_whose_ball_pivots_inside_the_corners_of_a_box_widening_upwards_is_too_large`).
  The ball's side contact lies below the top, where the leaning corner cylinder's axis has moved
  in by about the drop times the lean, so the ball centre, `R − r` from that axis, stands almost
  over the rim arc's centre of curvature: the top contact barely moves (or turns back) round the
  corner, `Reach::unfolded` cuts the chord's overhang beyond it below `LEAST_OVERHANG`, and the
  lofted tool's sections would cross there. Rounding these needs a tool whose sections are not
  fanned about the rim's curvature axis, or the fillet surface trimmed where it folds.
- [low · medium] Two edges alike in every other part of their names are told apart by
  `occurrence` (`naming/mod.rs`), their midpoints rounded to a 1e-4 grid and ordered by x, then y,
  then z: a midpoint within an ulp of a cell boundary can round either way after an upstream edit,
  and turning the sketch plane changes which world axis orders them, so a fillet's reference can
  resolve to the other edge without `Ambiguous` (`kernel-naming.md` calls the grid coarse enough
  never to swap them). Unreproduced; an order from the feature itself (the profile entity, the
  parameter along the generating curve) would not depend on placement.
- [low · hard] A traced silhouette in `hidden_lines` still misses a closed loop the search between
  the grid's nodes passes by (`hidden_lines/small_loops.rs`): a second loop in one cell, one in or
  next to a cell a contour crosses, one on a spline face of more than `MAX_BOUNDED_SPANS` spans or
  past the `MAX_SEARCH_POINTS` and `MAX_FOUND` budgets, and on a revolution whose profile is not a
  B-spline one between two rows where `n·d` shows no turn at them. A contour folding across a
  bounding edge between two samples is cut only where the slopes at both samples show the turn
  (`turning_points`), not where two folds share the gap.

## Saving and files

- [medium · easy] Save as template refuses the open model's own file only by plain path equality
  (`files/templates.rs:281`, `template_target`) and the files worker writes the template with no
  same-file or open-elsewhere check (`save_template`, `save_with` without history), so a picked
  path reaching the model's file through a link or another letter case, or naming a model open in
  another window, replaces that file with a copy without versions. Compare on the files worker
  with `same_file_blocking` and refuse a file another window holds, as `check_save_target` does.
  Done when a test saving a template through a symlink to the open model refuses and leaves the
  file's versions (builder).
- [medium · easy] Restoring an earlier version ignores what could not be read from it:
  `version_loaded` (`files.rs:2147`) applies `loaded.document` and says "Restored the version
  saved …" without reading `loaded.issues`, which Preview lists and Open reports, so a version
  with an unreadable record silently drops features. Report the issues as `finish_open` does and
  word the notice as a partial restore. Done when a restore of a `Loaded` with issues raises the
  report (builder).
- [medium · easy] A finished Fusion 360 download is handed on as a user drop
  (`cloud.rs:1520`, `FileCommand::Drop`) after the job is forgotten, so with any blocking dialog
  open or an import running `Files::dropped` (`files.rs:1869`) refuses it with "Finish with the
  open dialog before dropping files" or "Drop the files again", and the download is lost. Queue it
  in `queued_imports` to wait for the dialog, or keep the job and word the refusal for the cloud.
  Done when a UI test delivering the download with the Export dialog open imports it once the
  dialog closes (builder).
- [medium · easy] A failed save's notice is replaced by any later info notice
  (`Model::set_notice`, `model.rs:993`): clicking the size readout ("Copied …",
  `status_bar.rs:295`) or a quiet toggle takes it off the bar, and `save_failure` is kept but never
  shown again. Let passing info notices yield to a standing failure (`show_passing`'s rule), or
  show `save_failure` again once they pass. Done when a UI test fails a save, copies the readout and
  still finds the failure on the bar (builder).
- [medium · medium] A window whose graphics device cannot be reopened retries forever:
  `begin_frame`'s `Err` (`app.rs:3332`) is only logged, `FrameFailures` counts panics alone, and
  a failed recovery clears `recovery` (`caditor-render/src/lib.rs:790`) with the device still
  lost, so each frame starts another recovery thread. Nothing is drawn, the unsaved-changes prompt
  included, and the window cannot be closed. Count consecutive frame errors and give up as
  `GiveUp` does, journal kept. Done when a renderer stub failing every `begin_frame` ends the
  session after the limit (architect).
- [low · easy] The give-up message always says "unsaved changes are kept and offered when it starts
  again" (`app.rs:2677`), even when the status bar shows Not protected (`Model::unprotected`).
  Word it from `unprotected`. Done when a test with no storage worker gets the other wording
  (builder).
- [low · easy] Replace from file and Reload import count a STEP text shared by copies once per copy
  (`import.rs:408`, summing `stored_text_len`), unlike the import check (`stored_len`, a shared text
  once) and the writer, so a model of many shared copies can be refused as over
  `MAX_MODEL_RECORDS` when it would fit. Compute both sides with `stored_len`. Done when
  `replace_body` on imports sharing one `StepText` passes with a limit between the shared and the
  summed size (builder).
- [low · easy] A restore finishing after Version history was closed, opened again and another
  restore started takes the new one's index (`history.rs:184`, `finish_restoring`;
  `Event::VersionLoaded` carries no index): a damaged first version marks the second "Damaged",
  and the idle guard drops while the second still loads. Carry the index or a ticket in the event.
  Done when the `history.rs` test of that sequence marks the first version (builder).
- [low · easy] Naming a cloud send's file accepts Windows device names and a trailing dot
  (`files/cloud_send.rs:100`, `file_name`): `CON` aims the export at `CON.step`, which Windows
  maps to the console. Refuse them in words as the downloads do. Done when `file_name` refuses
  `CON`, `nul.step` and `part.` (builder).
- [low · easy] A default template stored with a path separator reports "caditor has no templates
  folder" (`files/templates.rs:63`, `path_of` returns `None` for both). Word the bad name apart and
  point to Preferences. Done when New model with `files.default_template = ../a.caditor` names the
  setting (builder).
- [low · easy] A Save As target check landing after the user chose Don't save still writes the
  file: `save_target_checked` (`files.rs:3938`) checks only the session, and `save_to` on a closing
  model starts a fresh storage worker (`model.rs:2121`), so an untitled model saved through the
  guard, then closed again with Don't save while its target was still being checked (up to the
  10 s handover wait), is written anyway. `OutputChecked` and `Replace(true)` (`files.rs:3958`,
  `:1610`) have the same gap. Drop the result once `closing` or `quit` is set. Done when a UI test
  holding the check, quitting with Don't save and releasing it writes nothing (builder).
- [low · easy] A panic in an event handler never reaches Suppress features or Give up:
  `FrameFailures::drawn` (`app.rs:2472`) zeroes the count after every redraw, so a handler that
  panics on every pointer or accessibility event resets the interface each time and the window
  never escalates as `app.md` describes. Zero the count only after a frame with no failure since,
  or count handler failures apart. Done when a test panicking in a handler between good redraws
  reaches `SuppressFeatures` (builder).

## Modelling

- [high · easy] Pressing a reach, revolve, value or place handle without moving changes the value:
  `follow` runs on the press frame (`viewport.rs:3066`) and rounds the absolute value to the step
  (`reach_handles.rs:431`, `value_handles.rs:468`, `turn_handles.rs:657`,
  `place_handles.rs:420`), so a 12.5 mm extrusion at a 5 mm step becomes 10 or 15, `has_moved`
  holds and the release applies it as an "Edit Extrude" step; a hole's position and a revolve's
  angle move the same way. Round the change from the grabbed value as `MoveDrag` does
  (`from + round((wanted - from) / step) * step`). Done when a `ui_tests/handle_drags.rs` press and
  release on an arrow of a value off the step leaves the document unchanged (builder).
- [medium · easy] Switching a pattern's Shape keeps its left-out instances (`pattern_panel.rs:446`
  applies only `reshaped.kind`, `Panel::change` keeps `skipped`), against `app-modelling.md`, so
  `[col,row]` keys of a linear grid leave out other copies of a circular, curve or points pattern
  and the row counts them. Apply the whole reshaped pattern. Done when a UI test leaving a copy
  out and switching Shape finds `skipped` empty (builder).
- [medium · easy] A drawing import landing in the background closes what is open:
  `import::place_drawing` (`import.rs:138`) runs `EditingCommand::Enter`, which drops the open
  feature panel, its pick and a typed draft (`editing.rs:1064`), and the switch notice "Finished
  Extrude 1 to edit Sketch 3" replaces the import's own. Land it without closing an open feature
  or pick (say where the sketch is), or as an `Action::Editing` whose switch carries a
  `SwitchBack`. Done when a UI test importing a DXF with Extrude open keeps the panel and shows the
  import notice (builder).
- [medium · medium] Session isolation reaches only the drawing (`scene::body_shown`,
  `scene.rs:381`): the 3D view's accessible description and items (`scene_description.rs:274`, its
  `Key` without the isolation), Select all, inverse, similar and whole body
  (`body_selection.rs:183`, `shown_bodies`; the tree's Select the whole body), selection pruning
  (`Pickable::is_available`, `selection.rs:569`), the analyses and Reach occluders
  (`analysis.rs:1138`), interference (`interference.rs:88`) and the Measure mass cards
  (`measure_panel.rs:572`) all read the document's hide flags only, so with one body isolated a
  screen reader lists the others, Select all takes them and Delete or Fillet act on them, Reach
  shades faces behind undrawn bodies and Measure totals bodies not drawn. Give them one "drawn"
  predicate taking `ViewportState::isolated`. Done when a UI test isolating one of two bodies finds
  the other in no description, selection, analysis, interference or mass card (architect).
- [medium · easy] A hole centred on a point counts as a lone free point
  (`hole_tools::lone_point`, `hole_tools.rs:589`, ignores the projection): the panel still offers
  Placed on, the place handles stand at the stored coordinates rather than the point, and dragging
  them commits a "Move Hole 1" that recompute undoes. Leave projected points out of `lone_point`.
  Done when after "Concentric with the selection" neither Placed on nor `PlaceHandles::of` is
  offered (builder).
- [medium · medium] A hole's Position X and Y refuse `name = expression` for a new parameter
  ("This value cannot be given a name here"): `positioned` (`hole_placement.rs:922`) writes only
  `SetSketchEntity`, which `Transaction::substituting` does not rewrite, so the naming marker is
  never found (`field.rs:1243`). Hold the position through a dimension the marker can reach, or
  build the named transaction in the row as `Held` rows do. Done when typing `w = 20 mm` in
  Position X adds `w` and places the hole (builder).
- [medium · easy] A Move ring's readout can name the wrong turn: `moved_words`
  (`move_manipulator.rs:928`) reads `(now * start.inverse()).to_axis_angle()` without taking the
  shorter branch, so with Turn about Z stored as 270° a +5° drag about X reads "Turn about X
  -355°". Negate the relative rotation when its `w` is negative. Done when `moved_words` for
  `from_turns = [0, 0, 270]` and a 5° X turn says +5 (builder).
- [medium · easy] Measure's mass card of a body without a mesh (body preparation cancelled, or
  meshing failed) says "Working out this body's mass properties." forever and the totals card is
  missing without a word (`measure_panel.rs:652`). Tell queued, stopped and failed apart and count
  meshless bodies in the totals line. Done when a UI test stopping body meshing reads a stopped
  card and the totals note (builder).
- [medium · medium] New sketch on a flat face whose name another face of the body shares is refused
  as "The selected face is made after this point in the tree", with the rollback bar at the end: a
  face of a split, moved body named "Extrude 7 side from Line 2, part 1 of 2" was refused from the
  ribbon and again clicked while choosing a plane. `attachment_in` (`sketch_placement.rs:232`)
  captures a `FaceReference` from the shown solid and resolves it in the body's state at the bar,
  which is that same solid, so the only way to fail is `ReferenceError::Ambiguous`: the two parts
  share their name and, here, their neighbours' names, and every error is mapped to `MadeAfter`
  (also `surface_in`, `:302`, and the edge and corner words). Tell same-named fragments apart where
  a sketch attaches (as `FaceKey`'s occurrence does for picking, or by the neighbours' edges) and
  give an ambiguous face its own words naming the pieces. Done when a test splitting an extruded
  ring into two halves, moving one and making a sketch on a split side face attaches it, and an
  ambiguous reference is refused in its own words (architect).
- [low · easy] The open solid panel's "Edit the sketch" does nothing for a suppressed or rolled-back
  sketch (`solid_panel.rs:434`; `enter` returns silently). Disable it with the tree's reason. Done
  when the click on a suppressed sketch gives that reason (builder).
- [low · easy] Switching Result away from Remove from body leaves Also cuts (or the operation body)
  picking with no row to stop it (`solid_panel.rs:1597`), each click then refused. Stop the slot's
  picking when the Result combo applies. Done when after the switch `reference_picking::current`
  is none (builder).
- [low · easy] Up to face, Along, Turn up to and Start on face turn every selection refusal into
  picking (`solid_panel.rs:583`, `:917`, `:1141`, `:1209`), so a selected plane made later is
  ignored without its `TargetError` words. Start picking only for `NoneSelected`. Done when picking
  Up to face with a later datum plane selected shows its refusal (builder).
- [low · medium] A negative extrusion distance runs `reversing::flipping_solid`'s 150 ms reach check
  (`body_reach.rs:23`) once for the draft and again for the commit (`solid_panel.rs:645`), so on
  a heavy body the preview can say Add and the commit Remove, and each keystroke can hold the frame
  that long. Commit the transaction the draft was built from and take the check off the UI thread.
  Done when the commit reuses the draft's verdict (builder).
- [low · easy] Measure's mass is `{:.2} g` or `{:.3} kg` (`measure_panel.rs:275`), outside `Units`
  and the Numbers preference: a 4 mg clip reads "0.00 g" and 999.996 g "1000.00 g". Round by
  significant digits through `Units`. Done when a 1 mm³ steel body reads its milligrams (builder).
- [low · easy] Section's Use selected counts every curve or region of one sketch as a plane
  (`section.rs:248`), refusing two lines of one sketch with "2 of the selected items give a plane".
  Count planes by their feature. Done when two lines of one sketch put the section on it (builder).
- [low · easy] Flipping a section plane keeps the offset's sign (`section.rs:180`), so Offset moves
  away from the side kept while `OFFSET_HOVER` says "into the side it keeps". Reword the hover and
  rule, or negate the offset on flipping. Done when the hover and the motion agree flipped
  (builder).
- [low · easy] A dimmed (stale) Measure readout keeps live Copy, New parameter and Keep menus
  (`measure_panel.rs:829`, `:1128`), acting on the previous selection. Disable them while stale.
  Done when a stale card offers no menu (builder).
- [low · easy] Measure says only points, edges and faces can be measured for an item that no longer
  resolves or a centre of mass not yet worked out, and nothing when a region and another item make
  no between reading (`measure.rs:603`, `:736`). Word each. Done when a region and an edge show why
  no Between card appears (builder).
- [low · easy] Measure shows its readings as current while the evaluation lags the revision
  (`measure.rs:1138`), so after an edit on a slow model the old distances and mass show at full
  strength. Treat a readout ahead of the evaluation as stale. Done when an edit held by
  `hold_evaluations` dims the readout (builder).
- [low · easy] A blend's Choose in the view adds nothing, silently, when the selected edges do not
  resolve on the body before the feature (`blend_panel.rs:404`, `blend_tools.rs:648`). Say how
  many were left out and why. Done when selecting an edge of a later feature warns (builder).
- [low · easy] A pattern spacing switched between Each and Overall grows (`pattern_panel.rs:126`,
  `respaced`): `10 mm` over four copies becomes `10 mm / 3` and back `10 mm / 3 * 3`. Undo a
  `x * steps` or `x / steps` of the same steps. Done when the round trip returns `10 mm`
  (builder).
- [low · easy] A face whose middle and 17×17 grid miss it is refused as curved
  (`hole_tools.rs:385`, `deepest_point` mapped to `NotFlat`). Give it its own words. Done when a
  thin L-shaped flat face gets them (builder).
- [low · easy] A full revolve is remembered as the text `full` (`last_values.rs:290`), which parses
  as a parameter named `full`, so such a model starts the next revolve one-sided. Store the full
  turn apart from expressions. Done when `Starts::resolving` with a parameter `full` gives no angle
  (builder).
- [low · easy] Move's Axis segment turns a selection refusal into the Z axis silently
  (`move_tools::first_axis`, `move_tools.rs:401`: two axes or a later one selected give "about Z"),
  and switching Centre to Axis keeps the X, Y and Z turns, which `placed` then applies about the
  axis's origin while the manipulator stands at the foot of the unturned centre
  (`move_manipulator.rs:253`), off the body. Show the refusal as `axis_change` does and place the
  manipulator from the whole placement. Done when two axes selected refuse in words (builder).
- [low · easy] Section fields are keyed by card position (`section_panel.rs:163`, `:219`), so
  removing a plane gives the next plane's field the removed one's invalid draft with its error.
  Key them by a stable id per plane. Done when removing plane 1 leaves plane 2's draft with it
  (builder).

## Technical drawings

- [medium · easy] A note being edited follows a drawing switch: `note_editing` holds only an
  `AnnotationId` and its text (`drawings_panel.rs:135`) and `refresh` resets the canvas and
  renaming but not it, so switching drawings opens the editor on the other drawing's note of the
  same id and Done replaces its text. Clear it, and `note_focus_pending`, when the chosen drawing
  changes. Done when a UI test editing a note and switching drawings leaves the other note alone
  (builder).
- [medium · easy] Exporting a sheet with a view that failed leaves the view out and reports plain
  success (`drawings_panel.rs:233`, `sheet_export.rs:34`; `is_ready` counts failed views ready).
  Name the failed views in a warning, or ask before exporting. Done when a sheet with a failing
  section view exports with a warning naming it (builder).
- [low · easy] A sheet export waiting for its views exports the drawing chosen when they finish
  (`export_when_ready`, `drawings_panel.rs:393`, builds the job from the current drawing), so
  switching drawings meanwhile exports the other one. Keep the drawing in the pending export. Done
  when a held export after a switch writes the first drawing (builder).
- [low · easy] A section letter freed by deleting a section is given to the next one
  (`drawings_panel.rs:885`), and the deleted section's lost dimensions, centre marks and leaders
  attach to the new view. Delete them with the section or skip letters still named. Done when a
  new section after deleting A has no annotations (builder).

## Sketch solver

- [medium · hard] A sketch with a closed centripetal spline tangent to a line at one of its fit
  points held on that line moves by 0.14 mm when solved again from its own result (seed 306204 of
  `a_solved_sketch_does_not_move_when_solved_again`, kept as the ignored
  `a_closed_spline_tangent_to_a_line_at_a_fit_point_held_on_it_stays_put_when_solved_again`). The
  spline passes through a point coincident with the origin and is tangent to the vertical axis, so
  the contact falls on that fit point and the tangency is a double root: at the solution the
  contact's row is the sum of the point's interpolation row and its coincidence. Each spacing round
  starts a few 1e-7 mm off, Gauss-Newton stops with a residual of 2e-7 shared among those three
  rows, and the retry perturbed by 1e-3 lands 0.01 mm away. Holding the tangent at the fit point
  itself, as a spline's end on a line already is (`Joints::spline_end_on`), would remove the double
  root, but needs the origin counted as a point on the axes and a form at a fixed parameter. The
  spline also passes one point twice; the cause found does not involve it.
- [low · hard] A sketch with a closed degree-one spline (a polygon of its control points) and a
  `Distance` dimension from it to another curve moves by 0.4 mm when solved again from its own
  result (seed 1555 of `a_solved_sketch_of_splines_of_chosen_degrees_does_not_move_when_solved_again`
  with `regraded` allowed degree one for closed splines, which it no longer does: `regraded`
  gives a closed spline at least degree two). The cause was not worked out.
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

## Sketching and expressions

- [medium · easy] In the Laptop input mode an Alt-drag orbit with a drawing tool active places a
  point on release: the orbit sets `navigating` so no press point is drawn, but `act_on_click`
  (`viewport.rs:4120`) counts the primary drag's stop as a click (`placed_by_dragging`) and
  `drawing.click` places it. Leave out a drag that navigated. Done when a UI test orbiting with
  Alt and the Line tool places nothing (builder).
- [medium · easy] Deleting or cutting a curve takes its end points even when they are projected or
  used elsewhere (`sketch_tools::with_their_points`, `sketch_tools.rs:1378`): drawing reuses the
  snapped point (`drawing::point_target`), so a line drawn from a projected body corner ends on
  the projection, and deleting the line unprojects it and drops its dimensions; a point a datum,
  mate, helix start, loft end or another sketch's projection names goes too and they fail, with no
  word that more than the line went. Keep projected points and points other features name. Done
  when deleting a line from a projected point keeps the point and its dimension (builder).
- [medium · medium] A grab snaps to points held coincident with what it moves: `Grab::moving_with`
  (`sketch_drag.rs:226`) leaves out only the grab's own points and their curves, so a point tied to
  the grabbed one by `Coincident` (from an earlier snap onto it) stays a target one solved frame
  behind the pointer, within `POINT_TOLERANCE`, and the drag sticks and jumps about 8 points at a
  time while labelling a snap to its own follower. Leave the points the grab drags along out of the
  targets. Done when a UI test grabbing such a point in 1 to 2 point steps follows the pointer
  (builder).
- [medium · easy] Double-clicking a collapsed dimension dot does not open its field, as the rules
  say it does: `pick` calls `open` (`annotations.rs:2289`) and `show_field` drops the field the
  same frame, the dimension not being laid out yet (`annotations.rs:2379`). Use `request_field`,
  as the keyboard does. Done when a UI test double-clicking a collapsed mark opens the field
  (builder).
- [medium · medium] A dimension added while its sketch is not settled is measured on the last good
  geometry and applied driving without a trial: `settled_sketch_result` is `None` while any
  recompute runs, and stays so after a recompute is cancelled or stopped
  (`settled_feature_result`, `model.rs:1080`), so `add_constraints_placed`
  (`sketch_tools.rs:1289`) makes every determination `Known(false)`. Changing a width to 30 and,
  before the recompute ends, dimensioning the opposite side adds a driving 20 that conflicts; with
  the recompute stopped every new dimension is driving whatever it measures. Queue the dimension as
  a `Pending::SketchShown`, or measure it on the trial worker, and say in `app-sketching.md` that an
  unsettled sketch waits. Done when a UI test holding the recompute adds the opposite side's
  dimension as a reference after it settles (builder).
- [low · easy] Hover lingers off the view under a sketch filter: `track_cursor` (`viewport.rs:2723`)
  leaves `last_pick_listed`, which the filter fallback (`viewport.rs:1986`) reads, so an item stays
  hovered after the pointer left. Clear it with the cursor. Done when leaving the view clears the
  hover (builder).
- [low · easy] Smart dimension drops a click silently when a staged body pick is gone
  (`dimension_click`, `viewport.rs:4483`, returns on `Err`). Show the `Unstaged::Gone` words. Done
  when the click names the body (builder).
- [low · easy] The Point tool's press-drag places two points: `place_press_point` places the press
  and the release click a second. Place one for a tool whose shape is one point. Done when a
  press-drag with Point adds one point (builder).
- [low · easy] Under Select a hovered sketch region hides body items (`body_hover`,
  `viewport.rs:2654`), against `app-sketching.md`'s "where the GPU hover is no sketch point". Let
  body corners and edges win over a region. Done when a corner inside a region hovers (builder).
- [low · easy] Clicking the view leaves a dimension label's Move to field open (`act_on_click`,
  `viewport.rs:4183`, clears moving and transforming, not `moving_label`), and Enter then moves the
  label from its old frame. Close it with the others. Done when a click closes it (builder).
- [low · easy] The waiting note "type to carry on" shows for the Move, Rotate, Scale, label and
  handle fields, where typing does not carry on. Word it per field. Done when those fields say what
  carries on (builder).
- [low · medium] A typed Move, Rotate or Scale queued while the sketch recomputes can be entered
  again on the next transform (`resubmitted`, `viewport.rs:6478`, read at 6385, 6444 and 6574),
  in the frame between `DropQueued` and `run_due`. Tie the resubmitted text to its field. Done
  when a new transform after a dropped queue starts empty (builder).
- [low · easy] Any typed text ending in "rho" is read as a conic's rho (`typed_point::rho`,
  `typed_point.rs:318`, splits the last three characters with no word boundary). Require a
  separate word. Done when `Brho` is not rho (builder).
- [low · easy] Fix and the other batch constraints refuse the whole selection when one item is
  reference, projected, a text or a gear (`sketch_tools.rs:245`, `:629`), with "it only uses
  reference or projected geometry" or "select the points or curves to lock". Skip such items as
  restated ones are, or name the one in the way. Done when Select all and Fix with a projected
  edge locks the rest (builder).
- [low · easy] A sketch-dimension field opened on the model is not held: `ModelDimensions::held`
  (`model_dimensions.rs:295`) reads only feature values, so a hidden sketch shown through hover is
  dropped with its open field and typed text once the field covers the label. Hold the sketch of
  an open field. Done when typing in such a field keeps it (builder).
- [low · easy] A dimension value committed while a constraint trial runs is refused as busy and
  lost, the field closed (`annotations.rs:2448`, `constraint_trial.rs:223`). Queue it as a
  constraint check is queued, or keep the field open. Done when a held trial and a dimension edit
  apply both (builder).
- [low · easy] `Verdict::Outdated` always says "add it again" (`constraint_trial.rs:303`), for an
  edited value or a constraint turned on too. Word it by `Intent`. Done when an outdated edit says
  to enter the value again (builder).
- [low · easy] Clicking a spline's last point with too few placed clears them silently
  (`finish_spline`, `drawing.rs:2850`), where Enter keeps them and refuses with
  `Refusal::SplinePoints`. Refuse the click alike. Done when the click keeps the point and says why
  (builder).
- [low · easy] Enter while choosing a sketch pattern's direction with nothing highlighted makes the
  pattern (`Patterning::finish`, `patterning.rs:1253`). Do nothing while choosing. Done when Enter
  there adds no step (builder).
- [low · easy] The blend curve's preview is kept by its end pair only (`blend_curving.rs:77`), so
  after the sketch moved the same ends preview the old curve while a click draws another. Key it by
  `SketchVersion` as `filleting.rs` does. Done when a moved point updates the preview (builder).
- [low · easy] Project every curve, Intersect body and Project the outline are not offered while
  Trim or a gathering modify tool is active (`viewport.rs:4992`), and their refusal says they work
  "only while a sketch is edited". Offer them, or say to leave the tool. Done when the palette
  under Trim gives the right reason (builder).
- [low · easy] Rotate and Scale's pivot (`sketch_drag::extent_centre`, `sketch_drag.rs:1115`)
  counts a text or gear by its anchor or centre, though `app-sketching.md` says their extent
  counts. Fold their half extents in, or correct the rule. Done when the pivot of a text and a point
  lies at the middle of what is drawn (builder).
- [low · medium] Two splines sharing a stretch shorter than two sample steps of both (about 1/128
  of each) are still searched as crossings by trim and break (`intersect::spline_spline`), so they
  are cut where their polylines cross: two cubics with equal knots sharing the four control points
  of one short span, and parting from it without crossing, are not cut there at all. A stretch
  long on either spline, such as a short copy of a piece of a long one, is met at its ends.
- [low · medium] A sketch's entity adders (`add_point` and the other infallible ones) still count
  into the unstorable range once the id counter reaches `FIRST_UNSTORABLE_ID`: only
  `add_constraint`, `add_text` and `add_parametric_gear` refuse as `SketchError::IdsExhausted`, and
  an entity at a reserved id is refused only when the document applies it (`ReservedId`). Making
  the entity adders fallible touches about 1,500 call sites.
- [low · easy] A geometric constraint added just after a conflict was removed skips its trial:
  `try_constraints` (`model.rs:1797`) applies untried whenever the evaluation says `Failed`, and
  the evaluation still says so until the recompute after the fix reports. Skip only when the
  evaluation is of the current revision. Done when a constraint added under a held recompute after
  Resolve is tried (builder).
- [low · easy] A point snapped to a crossing keeps the crossing when its second curve is undone
  mid-shape: `lost_anchor` (`drawing.rs:1222`) checks only `Target::entity`, the first curve, and
  `Draft::constrain` drops the second `Coincident` with a debug log, so the point sits at the old
  crossing held to one curve. Check every entity of `Target::involved`. Done when undoing the
  second curve steps the shape back (builder).
- [low · easy] Cut writes the clipboard and clears the selection before its removal is known to
  apply (`viewport.rs:5690`): cutting a line a revolve uses as its axis is refused
  (`EditError::EntityInUse`) but the selection is gone and the clipboard replaced. Check the
  removal first. Done when the refused cut keeps both (builder).
- [low · easy] Cut and Copy read the displayed sketch (`viewport.rs:5574`), which misses texts,
  gears and constraints added since the last good solve, so cutting a line whose end anchors such a
  text takes the anchor and the text, and the clip leaves out new constraints. Use the definition
  for `with_their_points` and `Sketch::clip`. Done when cutting under a failing solve keeps a text's
  anchor (builder).
- [low · easy] After a drag whose last frame was blocked, the kept notice compares the last wanted
  pose with the last good solve (`drag_solver.rs:544`, `Active::posing` set by every `Move`), so
  scaling a text says a parameter kept its height when none sets it. Keep the posing of the solve
  that produced `latest`. Done when a blocked last frame posts no kept notice (builder).
- [low · easy] With glyphs hidden (Alt+G) the keyboard highlight still steps through every
  constraint (`step_highlight`, `viewport.rs:5826`), so Space selects an undrawn constraint and
  Delete removes it. Leave non-dimension constraints out, or force the highlighted glyph shown. Done
  when stepping with glyphs hidden reaches dimensions only (builder).

## Interface

- [medium · easy] Alt+digit view shortcuts also type their digit: `dispatch` (`commands.rs:3418`)
  drops a taken key's `Event::Text` only without Alt, and egui-winit suppresses text only for Ctrl
  and Command, so Alt+1 for the front view also opens the typed-point field with "1"
  (`typed_point::open_from_typing`) while drawing, or overwrites an open feature's value. Drop the
  text of every taken chord. Done when Alt+Num1 with the Line tool leaves the field closed
  (builder).
- [medium · easy] The palette moves its highlight without scrolling to it (`palette.rs:667`
  scrolls only for the arrows and page keys): Home, End and an edited query put it on a row out of
  sight, whose name the detail line does not give, and Enter runs it. Scroll whenever the
  highlight changes. Done when End then Enter runs a visible row (builder).
- [medium · easy] A tree row dragged and released over Parameters or Principal reorders the feature:
  `drag_and_drop` (`feature_tree.rs:856`) measures the drop against `ui.clip_rect()`, the whole
  panel's scroll shared with those sections. Cancel a drop outside the feature rows. Done when a
  drag released over Parameters leaves the order (builder).
- [medium · easy] A queued command vanishes when the awaited recompute's followed readings move the
  revision: `poll_recomputer` (`model.rs:2089`) bumps it after the report, and `Queue::follow`
  (`queued.rs:166`) carries only a `ConstraintCheck`, so with a measured parameter a Move pressed
  during the recompute never starts and nothing says so. Follow every queued kind over a readings
  bump. Done when a UI test with a measurement and a queued Move starts the Move (builder).
- [medium · easy] Restore defaults on Graphics promises "vsync on, matching the display's frame
  rate … standard shading" (`preferences.rs:239`); the defaults are No limit and Enhanced, and the
  adapter going back to Auto is not said. Build the words from `Graphics::default()`. Done when a
  test finds the default labels in the text (builder).
- [medium · easy] Restore defaults resets what its words never name (`preferences.rs:212`,
  `sections.rs:393`): the input mode and orbit inversion on Navigation; the whole assistant section,
  the slicer program and the start card and Home on General; the inference kinds and size rounding
  on Sketching; the grid colour and refusal notes on Appearance, whose "normal contrast" is Follow
  the system. Make each tab's words from its sections, and consider keeping the assistant out.
  Done when every reset section is named (builder).
- [medium · easy] Following the desktop's contrast and reduced motion waits for input:
  `system_settings::store` (`system_settings.rs:53`) writes atomics and wakes nothing, so a change
  in the desktop, or its first answer at startup, shows only at the next mouse or key event. Wake
  the event loop on a change. Done when a stored change requests a redraw (builder).
- [medium · easy] Clicking Undo or Redo while a feature value field holds typed text redoes the
  undone step: the field commits as it loses focus in the same frame, the toolbar's `Undo` is pushed
  first (`app.rs:867`, panels at `:1053`) and the field's whole-kind `SetFeatureKind`, built from
  the document before the undo, applies after it, putting the undone value back and clearing redo
  while the notice says "Undid …". Let the commit run first or drop it, or refuse an `Apply` built
  on an older revision. Done when a UI test typing in a field and clicking Undo undoes the step
  and keeps or drops the typed value visibly (builder).
- [medium · easy] Fit view and the spoken position read the committed bodies while a move or
  feature draft is drawn elsewhere (`model_bounds`, `scene.rs:4082`; `scene_description.rs:296`),
  so a body previewed 500 mm away stays out of the fitted view. Fit the placed and drafted meshes
  while they are drawn. Done when a UI test typing a large Move offset and fitting frames the moved
  body (builder).
- [low · easy] A rename left in error outlives its feature (`panels.rs:112`, pruned nowhere), so
  after deleting or undoing it the Features section is forced open every frame. Prune `renaming`
  and `renaming_group` with the chosen rows. Done when deleting a feature mid-rename lets the
  section close (builder).
- [low · easy] Group features started from a member other than the first never focuses the rename
  field: `start_renaming` stores the member, the header uses the group's first
  (`feature_groups.rs:172`, `feature_tree.rs:2148`). Store the first. Done when the field takes
  focus (builder).
- [low · easy] The tree's cached Hide others offer ignores the principal view (`OfferBasis`,
  `feature_tree.rs:3024`, while `visibility.rs:815` reads it). Add it to the basis. Done when
  changing the principal view updates the offer (builder).
- [low · easy] A loaded keymap keeps colliding bindings (`Keymap::from_settings`,
  `commands.rs:3126`), the earlier command in `Command::all` winning, so a user's binding can lose
  to a later default. Prefer overrides, or settle collisions at load with a notice. Done when
  `keys.model.loft = ["Alt+E"]` makes Alt+E Loft (builder).
- [low · easy] The palette ranks every command of a category first for a query naming it
  (`palette.rs:847`, `fit` reads "Edit: Undo" as a start), shortest titles first. Rank category
  prefixes below title starts. Done when "edit" lists Edit feature before Undo (builder).
- [low · easy] Cancelled and Stopped recomputes hide the failed and waiting pills and the bodies
  being prepared with their Cancel (`status_bar.rs:474`). Draw them beside those pills. Done when a
  cancelled recompute keeps "1 feature failed" (builder).
- [low · easy] Clicking a dialog's dimmed backdrop cancels it (egui's `should_close`, forwarded by
  `widgets.rs:2622`), so Import options drops the read drawing. Ignore backdrop clicks. Done when
  a click outside Import options keeps it open (builder).
- [low · easy] Contrast refusals round the ratio: "is 4.5:1, below the 4.5:1 it needs"
  (`appearance.rs:856`). Round down or print two decimals. Done when 4.46 reads below 4.5 (builder).
- [low · easy] Every progress Cancel is named "Cancel" and the label, a polite live region, changes
  every second (`widgets.rs:174`). Name each after its job and announce phase changes only. Done
  when two progress rows give distinct names (builder).
- [low · easy] `switch_to` leaves `drag_blocking` set (`model.rs:2358`), so a model opened during a
  blocked drag shows `DRAG_BLOCKED` beside the pointer. Clear it there. Done when the cue is gone
  after the switch (builder).
- [low · easy] Undo of Restore defaults leaves the assistant's CLI discovery stale
  (`app.rs:532`). Refresh it as the reset does. Done when Undo shows the custom path found
  (builder).
- [low · easy] MCP allowed folders split on commas (`preferences/dialog.rs:918`), turning
  `/data/Models, v2` into a parent folder and a relative one. One folder per line. Done when that
  folder round-trips (builder).
- [low · easy] A typed API key is left unsaved without a word when Preferences closes
  (`preferences/dialog.rs:820`), while every other field applies. Save it on close or mark it not
  saved. Done when closing after typing a key keeps it or says so (builder).
- [low · easy] With a search open, Restore defaults acts on the selected tab, not what the results
  show (`preferences/dialog.rs:107`). Hide it or name the tab. Done when the search view explains
  it (builder).
- [low · easy] The default number format prints "-0.00 mm" and "-0.0°" (`units.rs:219`, the
  automatic branch skipping the minus-zero guard). Normalise the sign. Done when
  `readout_text(-0.003)` reads "0.00 mm" (builder).
- [low · easy] A computed plain value previews without a unit in millimetres and degrees, with one
  in other units (`attach_plain`, `units.rs:439`; `value_preview`): `2 * 3` reads "= 6". Show the
  field's dimension. Done when it reads "= 6 mm" (builder).
- [low · easy] The accessible item list stops at 400 without saying so
  (`scene_description.rs:22`). Add an item counting the rest. Done when a 500-entity sketch's list
  says 100 more (builder).
- [low · easy] Escape in a text field of Model properties or a parameter's Note closes the dialog
  and drops everything typed (`model_properties.rs:100`, `parameter_table.rs:1252`), which
  `app-files.md` documents. Let the first Escape leave the field (`widgets::escape_cancels`) and a
  second close, or ask before dropping typed notes, and update the rule. Done when Escape in Notes
  keeps the dialog (builder).
- [low · easy] Ctrl+Tab and Ctrl+Page Up/Down in `widgets::tabs` change the tab without moving
  focus (`widgets.rs:2475`), so the next arrow steps from the old tab, against `app-look.md`. Move
  the focus with the selection. Done when Ctrl+Tab then Right goes to the third tab (builder).
- [low · easy] A Close click in Configurations is lost when a cell commits in the same frame
  (`configurations.rs:253`, `outcome.or(footer)`), so the dialog needs a second click. Act on both.
  Done when typing in a cell and clicking Close closes (builder).
- [low · easy] Alt+N while choosing a plane does nothing and says nothing (`toolbar.rs:470` returns
  before `invoke`). Run it as Cancel new sketch, or refuse it in words. Done when Alt+N stops
  choosing (builder).
- [low · easy] An armed Zoom to box survives opening another model (`forget_document` keeps
  `box_zoom`), so the first click there selects nothing. Clear it. Done when a new model starts
  unarmed (builder).
- [low · easy] Delete and Backspace on a picked sheet annotation (`sheet_canvas.rs:281`, before
  `dispatch`) and while drawing are read raw, past the keymap, so Delete rebound to another command
  still deletes there. Read them through `DeleteSelection`'s bindings, or warn when Delete or
  Backspace is rebound. Done when a rebound Delete runs its new command on the sheet (builder).
- [low · easy] User themes beyond the 64th file are dropped without a word
  (`caditor-file/src/themes.rs:84`), and choosing one then says the file does not exist
  (`themes.rs:814`). Count what was left out and say so. Done when the 65th theme gets a callout
  (builder).
- [low · easy] Undo and Redo failures read "..": `"Could not undo: {error}. {HISTORY_KEPT}"`
  (`model.rs:1425`) after errors that end in a period. Trim it. Done when `ParameterInUse` reads one
  period (builder).

## STEP import

- [high · hard] A body whose faces meet only within the file's declared precision (CATIA and
  Autodesk exports whose tangent fillet splines sit micrometres apart) is bent where it can be
  (`step-read.md`, "Bent faces") and otherwise imports as flat facets. On a CATIA V5 export of 11
  bodies at 0.01 mm, bending makes one of the seven loose bodies exact. Two bend every side but
  leave one traced edge off its face at validation (3.6e-6 and 8.2e-5 mm); one fails tracing an
  end-to-end join of two fillets slanted on both (2.6e-3 rad apart); one has a side that is a pole
  or seam; one bends a face whose boundary then crosses itself in uv. In the VZ330 assembly 63
  bodies import as facets. The bent build refuses them for these reasons:
  - 25 have a corner of faces with no common point within the resolution. "Pulley (1)", "Pulley
    (2)", "Pulley (1) (1)", "Pulley(Mirror) (1)" and "X motor mount part A" and its mirror (3.4e-6
    mm) join two equal tooth-root cylinders 9.6e-6 mm apart, each exactly tangent to its own fillet,
    so snapping holds both (`round_faces`); moving one needs its fillet and the flank beyond to
    follow, or a rigid face turned into a spline it can bend. "Part 9 (1)" to "Part 14 (1)" miss a
    spline they lie on no line of by 2e-5 to 5e-5 mm; the Raspberry Pi connectors, "top (1)" and
    "powerswitch bracket" miss planes and cylinders by 1e-4 to 5e-4 mm.
  - 13 keep a traced edge that misses its vertex, tracing having failed across a near tangency:
    "gantry bottom" and "CPAP duct 15mm" (0.006 mm), "bottom (1)" (2.5e-5 mm).
  - 5 (the knobs) fail validation by 2e-6 to 2e-4 mm after every side bends.
  - 7 of the "PCB (1)" and "Blades (1)" splines have a target that jumps along a side (up to 0.0035
    mm) or a corner off the face it bends onto, as has "CPAP duct 18mm (1)" within 3.8e-7 mm.
  - 4 ("front handle1", "front handle2", "X motor mount part B (top)" and its mirror) have a vertex
    whose common point lies farther along the tangency than the precision.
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

## Viewer

- [low · medium · blocked by: wgpu's GL backend] On GL and other devices without texture view
  formats the multisample resolve still averages in gamma space. A resolve of its own (a pass
  reading the samples through a `texture_multisampled_2d` and averaging them in linear light) was
  tried: it matches the view-format resolve on Vulkan, but wgpu 30's GL backend binds a
  multisampled texture as `TEXTURE_2D` (`gles::Texture::get_info_from_desc` never chooses
  `TEXTURE_2D_MULTISAMPLE`), so every sample reads as zero there and the frame comes out black. It
  needs that fixed in wgpu, or a GL-only blit resolve into an sRGB texture.
