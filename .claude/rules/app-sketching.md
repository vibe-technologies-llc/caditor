---
paths:
  - "crates/caditor/src/editing.rs"
  - "crates/caditor/src/sketch_drag.rs"
  - "crates/caditor/src/sketch_handles.rs"
  - "crates/caditor/src/drag_solver.rs"
  - "crates/caditor/src/drawing.rs"
  - "crates/caditor/src/trimming.rs"
  - "crates/caditor/src/modifying.rs"
  - "crates/caditor/src/offsetting.rs"
  - "crates/caditor/src/offset_preview.rs"
  - "crates/caditor/src/mirroring.rs"
  - "crates/caditor/src/patterning.rs"
  - "crates/caditor/src/sketch_pattern_panel.rs"
  - "crates/caditor/src/sketch_pattern_arrows.rs"
  - "crates/caditor/src/filleting.rs"
  - "crates/caditor/src/shapes.rs"
  - "crates/caditor/src/shape_modes.rs"
  - "crates/caditor/src/snap.rs"
  - "crates/caditor/src/snap_index.rs"
  - "crates/caditor/src/size_steps.rs"
  - "crates/caditor/src/inference.rs"
  - "crates/caditor/src/body_snap.rs"
  - "crates/caditor/src/body_picks.rs"
  - "crates/caditor/src/outlining.rs"
  - "crates/caditor/src/tracking.rs"
  - "crates/caditor/src/sketch_tools.rs"
  - "crates/caditor/src/sketch_toolbar.rs"
  - "crates/caditor/src/constraint_names.rs"
  - "crates/caditor/src/constraint_palette.rs"
  - "crates/caditor/src/sketch_status.rs"
  - "crates/caditor/src/display.rs"
  - "crates/caditor/src/annotations.rs"
  - "crates/caditor/src/annotation_layout.rs"
  - "crates/caditor/src/model_dimensions.rs"
  - "crates/caditor/src/feature_values.rs"
  - "crates/caditor/src/value_shapes.rs"
  - "crates/caditor/src/typed_point.rs"
  - "crates/caditor/src/viewport.rs"
  - "crates/caditor/src/dimensioning.rs"
  - "crates/caditor/src/blend_curving.rs"
  - "crates/caditor/src/tidying.rs"
  - "crates/caditor/src/tidy_panel.rs"
  - "crates/caditor/src/gearing.rs"
  - "crates/caditor/src/centre_aim.rs"
  - "crates/caditor/src/gear_panel.rs"
  - "crates/caditor/src/constraint_trial.rs"
  - "crates/caditor/src/constraint_remedies.rs"
  - "crates/caditor/src/symmetric_drawing.rs"
  - "crates/caditor/src/tangent_circling.rs"
  - "crates/caditor/src/texting.rs"
  - "crates/caditor/src/text_panel.rs"
---

# Sketch editing in the app

Default keys come from `Command::default_shortcuts`, not from here. A tool or command listed
without a key has none (every free one is taken) and is reached from the Sketch menu, the palette,
the sketch ribbon's group menus (`app-look.md`) and, for off-ribbon tools, a partner's arrow menu.

## Editing context

- A context, not a mode: `editing.rs` holds the edited sketch and the active `Tool`, changed by
  `Action::Editing` commands that `app::perform` routes after the UI pass. It ends by itself when
  the sketch disappears or another document opens.
- Entering records `editing::Entered` (the sketch, the `UndoMark` from when the batch that entered
  it began, and whether a step of that batch added it), as an open feature records `Opened`.
  Cancel sketch (`Command::CancelSketch`, `EditingCommand::CancelSketch`; palette, Sketch menu, the
  compact cross left of Finish sketch on the ribbon, over Look at sketch) takes back every step since that mark as one
  new undoable step: the steps' inverses (`Model::undo_steps_since`) concatenated into one
  `Transaction` labelled by `cancel_title`, so Undo brings the whole session back at once; when the
  only step is the sketch's own creation it is undone instead, so it leaves no trace and Redo makes
  it again. It refuses as an open feature's cancel does (`changes_since`, shared with
  `SketchEditing::cancelling`): `UndoneBeyond` once Undo went below the mark (the step is in Redo, `Editor::is_undone_past`; the
  words say to redo back to it), `HistoryChanged` once the history no longer holds it, `ChangedElsewhere`
  for a step touching more than the sketch and parameters it owns. Undo inside the session moves
  steps to redo, so they are not among the steps since the mark and stay undone; the cancel step,
  like any apply, clears redo. A new sketch left with no entities or constraints is removed by
  Finish and Escape (`SketchEditing::finish`, `remove_empty`) the same way ("Remove the empty
  Sketch N", or undoing its creation), with an info notice saying Undo or Redo brings it back. An empty one that features already use
  (`Document::dependents_of`) is kept, and an info notice names it and the first user ("Kept the
  empty Sketch 1: Extrude 1 uses it.").
- Opening a feature, entering another sketch, or New sketch closing what was open
  (`editing::switches`) is a switch: `SketchEditing::note_switch` keeps what closed and
  `announce_switch`, run by `app::perform` after the batch, posts "Finished <closed> to edit
  <next>" (or "to start a new sketch"), unless the batch posted a warning or error or the feature
  opened is built on the one closed (`Document::dependents_of`): extruding the edited sketch is the
  expected way on and says nothing, while a switch to unrelated work is told. When the batch
  also changed the document the notice carries a `SwitchBack`: its Undo button
  (`EditingCommand::SwitchBack`) undoes the batch's steps and restores the closed sketch's
  `Entered` or feature's `Opened`. A feature closed for another feature says nothing.
- Entering faces the camera to the plane, fits it, dims other features (unpickable) and keeps only
  that sketch selected; with Preferences › Sketching › Opening a sketch off
  (`Sketching::look_at_on_entering`, handed over by `ViewportState::set_sketching`) the view stays
  where it is. `Command::LookAtSketch` (Alt+Shift+V) returns to the facing view, and turns it a
  quarter turn when already facing.
- The edited sketch, its origin and axes and the drawing preview go on `Layer::Front`
  (`render.md`), so a body never hides or z-fights with them.
- Slice the bodies at the sketch plane (`SectionCommand::SliceSketch`, session-only in
  `ViewportState::sketch_slice`) cuts away the side the normal points to while a sketch is edited:
  `ViewportState::shown_section` puts the edited plane, hatched, first among the section planes
  (`app.md`). Faces on the plane are kept (`section_slack`); the edited sketch is never cut.
- Clicks and primary drags select with Select; a drawing tool (`Tool::draws`) draws and the modify
  tools (`Tool::modifies`) act on what is under the pointer. Escape backs out one step in the order
  of `ViewportState::escape`, ignoring key repeats (`pressed_without_repeat`), so a held Escape never
  walks on to finishing the sketch. Its last step, finishing the sketch, is taken only while
  `Sketching::escape_finishes` (Preferences › Sketching › Escape, on by default); off, Escape stops
  at clearing the selection and the Select prompt names only the Finish keys. The Select and Finish
  tooltips (`SELECT_KEY`, `FINISH_KEYS`) say when Escape reaches them.

## Dragging, box selection and selection commands

- With Select, a primary drag starting on a non-reference entity of the edited sketch is a `Grab`: a
  point, line, arc or spline moves its points by the pointer's offset, a circle alone changes radius,
  and a selected grabbed entity moves every selected entity. A grab takes only what `movable`
  allows (`sketch_drag.rs`, as Move, Rotate and Scale): projected items are left out of the grab's
  points, so a projection is never its handle, never lands the group and never gets a
  `Drag::Point`, and stays a snap target; grabbing a projected item is refused (`Unmovable`).
- Each pointer move sends `DragCommand::Move`; `SketchDragging` (in `Display`) gives the newest to its
  worker thread, which drops older unstarted ones and solves each from the previous solution of the
  drag (`solve_from`). Results show through `DisplayedSketches::show_dragged`.
- A grab snaps while snapping is on or Alt is held, and Ctrl is not (`ViewportState::grab_snapping`,
  `Grab::follow`). Its handle (the grabbed point or, for a curve or selection, the moving point
  nearest the press) goes through `tracking::land` on the displayed sketch, ignoring every moving
  point, every point held coincident with one (`held_coincident`, through any chain of `Coincident`
  constraints, since it is solved one frame behind the pointer) and every curve using any of them; Alt lands as a held snap does (`Hold`). Any other moving point may
  land instead (`Grab::snapper_landing`): `snap::nearest_moved` buckets the moved points by screen
  cells of the snap radius and walks the sketch's point, middle, centre, quadrant and axis end
  targets once (not crossings, tracks or body items), dropping a target outside the moved points'
  screen box widened by the radius as the walks build the targets (centres aside) and before any cell is looked up, so a frame stays linear in the
  sketch and the selection; the moving point nearest one, when nearer than the handle's own point-like or grid
  landing (else within `POINT_TOLERANCE`, `HELD_POINT_PULL` with Alt), keeps the target that won
  the distance comparison (`Grab::landed`); with Alt its reach is also limited by its own grid
  crossing. A circle dragged alone changes its radius and snaps to a sketch point near its moved
  rim (`Grab::follow_rim`, respecting the offset from the press and the radius floor); release adds
  `Coincident` of that point with the circle (`Join::rim_of`, which
  `reached` also checks against the solved radius). Tracks and extensions work as while drawing, from the grab's own `Acquired`. It snaps to body
  items too (`Grab::snapping_to_bodies`, handed to `tracking::land`, whose tracks take body anchors
  and whose `onto_body` takes body targets): where no point-like target was found, a body corner,
  middle or centre, else the midway between the two body points it passed over last, else, with no sketch curve taken, an edge, crossed by a track as a sketch curve
  is (`on_curve`), the label naming body items and anchors as drawing's does (`Landing::label`
  with the grab's `BodySnaps`); with Alt they pull as in the held snap (Snapping). Release sends the
  target's and sketch tracks' constraints (`Landing::joins`, worked out on the displayed sketch each
  time the landing is found and kept in `Grab::joins`), the body target as `Join::body` and each
  track from a body anchor as `Join::tracks` (`BodyTrack`: the track and its item's `BodyJoin`) with
  `DragCommand::Finish`; `Model::commit_drag` adds them to the settle transaction when the solved
  point reached the landing, leaving out any the sketch refuses, already has or contradicts.
  `body_picks::body_joins` projects each body item once (reusing the sketch's projection or one an
  earlier item of the same release made) and joins the point to it (`Holding::On`) or holds it on
  the track through it (`Holding::Along`, `Track::holding`); `reached_with_body` tries it in a
  scratch transaction, drops each item whose only use was a constraint left out until none is, and
  makes the kept projections in the settle transaction, so the drag, its projections and their
  constraints are one undo step and no projection is left unused.
- Release commits one `settle_sketch` transaction and the dragged shape stays until an evaluation of
  that revision reaches the sketch, so it never jumps back. Escape, another edit or document, or a
  drag begun on an older revision drops it. A drag still solving at release carries its revision in
  `Finished`; `Model::commit_drag` drops a solution arriving after the revision moved on (an undo
  meanwhile) with a notice, so the undo and its redo stand.
- A drag begun while the last is still finishing (released, or a typed Move, Rotate or Scale, which
  sends `Move` and `Finish` together, before the worker answered) waits behind it rather than
  replacing it: `SketchDragging` queues its moves (the newest kept per drag), finish and cancel as
  `Queued`, and starts nothing until the finishing drag's `Finished` is out. `Model::dragged` commits
  that one, then `SketchDragging::resume` starts the queued drags in order from the sketch shown
  after the commit at the new revision, so each is its own undo step and the later never undoes the
  earlier; a first drag outlived by its revision still gets its notice before the next starts.
  Escape and `cancel_held` then drop only the queued held drag, never a released one still solving.
- When the worker cannot solve its newest frame (`Polled::blocked`, a `Blocking`;
  `Model::drag_blocked`), the viewport says `DRAG_BLOCKED` beside the pointer (polite live region) and
  the geometry stays at the last good frame, followed by the constraints the failed solve named
  (`drag_solver::limiting`, from its conflict; `Model::drag_limits`, two named and a count of the
  rest) and bare when it named none; with constraints conflicting at rest `DRAG_CONFLICT` names them
  instead (`Model::sketch_conflict`), as does the notice when the drag ends. A drag starting on projected geometry or the edited sketch's
  origin or axes is `PrimaryDrag::Unmovable`: nothing moves, no box, and it says why until release
  (`PROJECTED_STAYS`, `REFERENCE_STAYS`).
- A primary drag elsewhere draws a box: left to right a window taking what lies inside (curves
  faceted as drawn, `app.md`), right to left a crossing box; with Select and a lasso on, a freehand
  outline (`app-input.md`). It replaces the selection (Shift or Ctrl adds); a point is left out when a
  curve it belongs to was taken. Delete and Cut take the selected curves' points too
  (`sketch_tools::with_their_points`, read from the definition), except the origin, a projected
  point, a point another feature names (`Document::entities_named_in`: datums, mates, helix starts,
  loft ends, other sketches' projections) and any point a curve, text or gear that stays still uses,
  so a box and Delete leave no lone points behind and a line drawn from a projected corner leaves the
  corner and its dimensions (`remove_sketch_items` alone removes a curve and keeps its points). Double-clicking a curve (no tool) selects its chain, the lines and
  arcs joined end to end that Offset would take (`Sketch::offset_chain_through`).
- Select what is still free (`Command::SelectFree`, `sketch_drag::select_free`) selects points and
  curves not `EntityState::FullyConstrained` in the settled solution (`Model::settled_solution`),
  leaving out projected and reference geometry and points of taken curves; refused with `SelectionError::NotSolved`
  or `NOTHING_FREE`. The degrees-of-freedom pill runs it. Select all and Select free check
  availability each frame with early exits (`can_select_all`, `can_select_free`).
- Split (`Command::SplitCurve`, `sketch_tools::SplitChange`) takes one selected point and the line,
  arc, elliptical arc or spline selected with it or the one such curve it lies on by
  `Coincident`; else `NOTHING_TO_SPLIT`. A point placed on a curve first (the Point tool snaps onto
  it) gives a split anywhere. Break (`Command::BreakCurves`, `BreakChange`) breaks each selected
  line, arc, elliptical arc and spline at every crossing with other curves and the axes in one
  transaction (`sketch.md`, Break); else `NOTHING_TO_BREAK`.
  Add a control point (`Command::InsertSplinePoint`, `SplinePointChange`, in the Modify menu, the
  context menu and the palette) takes the selected splines, or one spline and a point near where it
  goes (also a lone point held on one spline by `Coincident`), checks each
  (`Sketch::check_point_insertion`, `CannotInsert`) and inserts keeping the shape
  (`Sketch::insert_control_point`, `sketch.md`); else `NOTHING_TO_INSERT`. A held neighbour
  point fails the transaction as a warning notice (`Insert`).
  Raise and Lower spline degree (`Command::RaiseSplineDegree`, `LowerSplineDegree`,
  `sketch_tools::DegreeChange` with a `DegreeStep`, beside it in the Modify menu and the palette)
  take the selected splines that `Sketch::check_spline_degree` accepts one degree higher or lower
  and set each (`Sketch::set_spline_degree`, `sketch.md`) in one transaction; else
  `NOTHING_TO_RAISE` or `NOTHING_TO_LOWER`, or the sketch's refusal (`Degree`) as a warning notice.
  Add a tangent handle (`Command::AddTangentHandle`, `sketch_tools::HandleChange`, beside it in
  the Modify menu, the context menu and the palette) takes one selected fit point of one fit
  spline, open or closed, (the spline selected with it when several hold the point) without a handle there, else
  `NOTHING_TO_HANDLE` or the sketch's refusal (`CannotHandle`), and adds the construction line and
  `SplineHandle` (`Sketch::add_spline_handle`) through `reshape_sketch`. The handle is an ordinary
  construction line: its free end drags and snaps like any point, and its tangent glyph sits on the
  line (`annotation_layout::glyphs_of`), where Disable and Delete reach the constraint.
  Respace (`Command::RespaceFitSplines`, `RespaceChange`) turns selected evenly spaced fit-point
  splines (files saved before centripetal spacing) into centripetal ones
  (`Sketch::respace_fit_spline` through `reshape_sketch`); else `NOTHING_TO_RESPACE`.
- Move selected geometry opens the typed-point field (`app-input.md`) as "Move to", solved like a
  drag; button and command share availability (`Moving::offered`). Move, Rotate, Scale and their
  handles take only geometry that can move (`sketch_drag::movable`: projected geometry, the origin
  and axes are fixed for the solver); a selection holding nothing else is refused naming the remedy
  (`MoveError::Projected`, `TransformError::Projected`: keep the selected projections as ordinary
  curves), never previewed and then left where it was. Activating Move, Rotate or Scale
  also shows 2D transform handles on the canvas (`sketch_handles.rs`, `SketchHandles`, rendered in
  `Overlay::sketch_handles`): X and Y axis arrows and an XY plane square, plus a rotation ring and
  scale handle when the selection can rotate/scale about its pivot (`pivot_and_transformable`).
  Dragging a handle (`PrimaryDrag::SketchHandle`, `SketchHandleDrag`) solves live through
  `SketchDragging` with snapped increments (`Ctrl` free) and pointer readouts, committing one
  undoable step on release; Escape mid-drag cancels and restores geometry, and Escape at rest
  dismisses the handles. Clicking a handle focuses the typed-value field for that handle's delta,
  angle or scale factor (`type_sketch_grip`, `apply_typed`, `preview_typed`). While the field is open,
  `Moving::preview`, `Transforming::preview` and `preview_typed` show the anchor or pivot marker and
  a live ghost (`sketch_drag::ghost`) of exactly what the committed transform moves: the items
  `movable` takes (never projected geometry), lone points as points, curves faceted, texts lettered
  and gears outlined in the pose `Sketch::poses` gives them, kept values included. Positions and the relative anchor
  are taken afresh from the displayed sketch at Enter (`Moving::refreshed`, `Transforming::refreshed`),
  so a drag or undo made while the field waited is not undone; gone geometry or a recalculating
  sketch leaves the field open with the reason; a recalculating one also queues the entry
  (`queued::Rerun::Typed`, `ViewportState::resubmit_typed`), entered again once the sketch is shown,
  and closing the field drops it. The entry is kept with the field's label and only that field takes
  it back, and one frame is all it is held (`type_points`), so a queue dropped while the field is
  closed never starts the next transform with it. A field left by a click waits muted; only the
  drawing and value fields carry on when typing resumes (`typed_point::Resume::Typing`), the Move,
  Rotate, Scale, label and handle fields say to click the field (`TypedPoint::resume_by`, `Resume::Field`,
  `typed_point::WAITING_FIELD_HINT`). Rotate and Scale (`Command::RotateGeometry`,
  `ScaleGeometry`; `sketch_drag::Transforming`) open the same field as "Rotate by" (degrees unless a
  unit is named, counter-clockwise) or "Scale by" (a factor above zero), acting about the one selected
  point no selected curve uses (a lone point or the origin), else the centre of the selection's
  extent (circle rims, whole ellipses, and the lettered outline of a text or the toothed outline of a
  gear, `ellipse_half_extent`, `drawn_extent`); a scale
  also scales selected circles' radii. A lone point with nothing to turn about is refused in words;
  a lone text or gear turns and scales about its anchor or centre. One `sketch_drag::Placement` (shift, turn or scale about the pivot) maps every point, radius and
  pose for the typed field, the handles and the MCP tools alike (`Placement::drags`, from the
  `points_of`, `circles_of` and `poses_of` taken when the transform starts). A selected text or
  gear is also turned and scaled, not only moved by its anchor or centre: Rotate and Scale send a
  `Drag::Text` (the text's height and angle wanted) and a `Drag::Gear` (its pitch radius and turn
  wanted) beside the point drags, the solver poses them (`sketch-solver.md`), and
  `Model::commit_drag` writes the posed texts and gears into the same settle transaction
  (`settle_sketch_items`), one undo step. A value an expression with a parameter sets is kept, as a
  dimension holds a curve, and so are a sprocket's size and a meshing gear's size and turn when its
  driver does not turn or scale with it; the commit then says what was kept in an info notice
  (`sketch_drag::kept`, `kept_notice`: "Scale 2 items kept the height of Text 3, which a parameter
  sets."), and the MCP answer reports it as not `reached`. The notice compares the poses of the
  solve that produced the sketch committed, not the last one asked for, so a last frame the solver
  blocked posts none (`Solution::posing`).
- Copy, Cut and Paste (`Command::CopyGeometry`, `CutGeometry`, `PasteGeometry`) work through a
  `SketchClip` (`Sketch::clip`): selected curves with their points, lone points, construction flags
  and every constraint among them (inactive staying inactive), never reference geometry or a
  constraint reaching outside. Copy writes system clipboard text
  (`caditor_file::sketch_clipboard_text`, `file-format.md`) with the parameters its dimensions use, so
  another caditor pastes it; the last text copied stands in only when the clipboard holds no text.
  Copy and Cut read the sketch's definition, not the displayed one, so texts, gears and constraints
  added since the last good solve are in the clip and keep their anchors. Cut checks its removal
  (`Document::check`) before it writes the clipboard or clears the selection: a refused cut, such as
  a line a revolve uses as its axis, says why in a notice and changes nothing.
  Paste (`read_sketch_clipboard`) refuses foreign, damaged or newer text, or features, in a notice.
  It is one transaction (`Sketch::paste` on the working copy under fresh ids, a `Fix` moving with the
  copy), centred under the pointer when on the sketch, else in place in another sketch or shifted by a
  quarter of the copy's size into the sketch it came from, and selects the result. Dimensions keep
  same-named parameters of the target model, else take the copied value, and a notice says how many
  became numbers.

## Drawing tools

- `drawing.rs` holds the tools' state and `shapes.rs` their geometry (per-shape constraints and
  degrees of freedom are in `shapes.rs` and its tests). The drawing is keyed by a `Shape` (tool plus
  way). Changing either carries the points placed so far when they mean the same in the new shape
  (`carries_points`); otherwise a tool change drops the shape in progress, while a change of way
  within a tool (`Drawing::refuses_mode`, checked in `app::perform` before `SetMode`) is refused in a
  notice telling to finish or cancel first. Each finished shape is one transaction, settled first;
  inferred constraints are checked with `Sketch::check_constraint` on a shadow sketch and skipped if
  refused. A shape with no size gets a `Refusal` (a notice for a click, the field error for a typed
  point).
- A press that drags or is held too long to be a click still places a point at its release (egui
  reports a drag, `ViewportState::click`). With nothing placed and the release at least
  `DRAG_DRAWS_FROM_PRESS` from the press, the press position is placed first (`place_press_point`),
  so one press-drag-release draws a line, rectangle or circle (with Point the press places the one
  point and the release places no second); in a line chain a drag from its last
  point draws a tangent arc. `Drawing::readout` shows the size so far below the snap label.
- Ctrl places the point exactly under the pointer: no snapping, no guides (`Drawing::place_freely`),
  and no tangent arc start. Snapping off (`Command::ToggleSnapping`, session-only in
  `ViewportState::snapping`, starting as Preferences › Sketching says, `StartingToggles`) equals holding Ctrl always, except Alt still snaps; the prompt then says
  "Snapping off" before the Alt hint. Ctrl wins over Alt (AltGr arrives as Ctrl+Alt on Windows). The
  pointer is on the sketch only within `MAX_LENGTH` of the origin, so an edge-on view cannot place a
  point at an enormous distance.
- A size set by the pointer moves in round steps (`size_steps.rs`, `SizeSteps`, from
  `Drawing::in_round_steps` at the end of `Drawing::place`): the finest 1-2-5 step at least
  `FINE_POINTS` on screen at the view's zoom, and within `ROUND_PULL_POINTS` of a multiple of the
  next rounder step (`Step::rounder`: 1 to 5, 2 to 10, 5 to 50) that multiple, so a rectangle
  dragged to 24.8 by 25.3 is 25 by 25 without a typed value. It rounds each side of a
  two-corner or centred rectangle (a centred one's whole side; a side a level or upright track
  holds is left, and a corner a slanted track holds, parallel or square to a line or on its
  perpendicular bisector, keeps its place so the size shown is the size drawn), the
  reach from the first point of what `Shape::sized_from_first` sizes that way (a line's length,
  the whole length of a line from its middle and a centred slot, a circle's radius, an arc's, a
  polygon's, an ellipse's major radius) and the widths `WidthTarget::in_steps` measures (a
  three-point rectangle, a slot, an ellipse's minor radius). Only a point placed free or on a
  direction guide is moved, along its own ray: a snap, a track, the grid, an equal length, a
  locked heading or length and a typed point keep their place, and Ctrl or snapping off leave the
  size under the pointer. Nothing is constrained by it; the readout shows the rounded size.
  Draw in round sizes (`Command::ToggleSizeRounding`, session-only in
  `ViewportState::size_rounding`, on at start unless Preferences › Sketching says otherwise,
  `StartingToggles::size_rounding`) turns it off.
- Line has two ways (`LineMode`): from one end (the default, chaining as below) and from its middle.
  From its middle, the first click places the middle and the second an end; the other end is the
  end mirrored through the middle (`Draft::line_from_middle`), placed free with no inferred
  coincidence, and the middle stays a point held by `Midpoint` on the line (4 degrees of freedom).
  The end snaps and is aligned from the middle as a line's end is from its start (horizontal,
  vertical, parallel, perpendicular, tangent), but takes no equal length, since the length from the
  middle is half the line's. It draws one line, no chain (no pending point, `Drawing::finishable`
  refuses), and the tool keeps the way. A length typed from the middle (lone, `@length < angle` or
  held with `<`) is the whole line's (`typed_point::Reach::BothWays`, from
  `Drawing::typed_reach`), and its dimensions go on the line (`SizedTarget::LineFromMiddle`: a
  `Distance` between the ends and the `Angle` from the x axis). The chain-only behaviour below
  (`Drawing::chains_lines`: tangent arcs from the chain, resting, Stop here) belongs to the first way.
- Lines and tangent arcs chain, each joined to the last end by `Coincident`, until Enter, Escape, a
  click on the last point, or a line closing on the chain's first point (`Drawing::finish` gives
  `Ended::Stopped`). Splines finish on Enter or a click on the last point and close (periodic,
  `SplineKind`) on a click on the first once three are placed (a typed point there too); Enter or a
  click on the last point with too few points keeps them and is refused (`Refusal::SplinePoints`,
  `ClosedSplinePoints`). Backspace
  or Delete (`KEPT_WHILE_DRAWING`) takes back the last point; `Command::TakeBackPoint`, `FinishShape`
  (chains and splines only, `Drawing::finishable`) and `CancelShape` do the same without keys. Each
  continuing segment records its anchor (`ChainStep`); taking back undoes the last segment
  (`EditingCommand::TakeBackSegment`, an undo without the message a plain Undo posts,
  `app-look.md`) when it is the newest undo step, and when the anchor's point is gone the chain
  steps back to the newest anchor still there rather than ending; an anchor is gone when any
  entity its snap involves is (`Snap::involved`: both curves of a crossing), as it is for a shape
  in progress (`Drawing::sync`).
- A tool change drops the shape in progress but a line chain whose last segment is the newest undo
  step is kept at rest (`Drawing::resting`, `Resting`: the end, the steps and the `UndoMark`). Back
  in the Line or Tangent arc tool with nothing placed, Backspace (`Drawing::resume_chain`, from
  `ViewportState::take_back_point`; `Drawing::can_take_back` also gates `TakeBackPoint` and
  `ViewportState::is_drawing`, which keeps Backspace from `DeleteSelection`) puts the pen back at
  the end and takes the last segment back as mid-chain. The chain is forgotten (`Drawing::sync`)
  when the undo mark differs (any other change, undo, redo), the edited sketch is another or none,
  or a point is placed; undo then redo does not bring it back.
- An arc runs the way the pointer swept round its centre; a typed end goes the shorter way
  (`Sweep::aim`), and Reverse sends either the other way. The end is projected onto the circle through
  the start and keeps its snap only if the target lies on that circle.
- An ellipse is its centre, the major axis end (levelled from the centre like an arc's start, kept by
  `HorizontalPoints` or `VerticalPoints`) and a width point that never snaps, its distance from the
  major axis the minor radius (`shapes::ellipse_through`). An elliptical arc's third point sets the
  minor radius likewise and starts the arc where the ray from the centre through it meets the ellipse
  (`shapes::toward_on_ellipse`); its end is the same projection, running the way the pointer swept
  (`Shape::sweeps_from`).
- A conic (`Tool::Conic`, Curve group) is its start, end and apex, where the end tangents meet
  (`Draft::conic`, a `SplineKind::Conic`); an end on its start (`Refusal::ConicEnds`) or an apex on
  the line through the ends (`ConicApex`) is refused. Its rho (0.5 until set, kept while caditor
  runs) is typed as `0.3 rho`, the word apart from the value (`typed_point::rho`, dimensionless, 0.01 to 0.99); an expression using
  parameters also gives the conic a `Rho` dimension holding it.
- A tangent arc starts on a point ending a line, arc or spline (the newest if several) and leaves
  along that curve's direction with a `Tangent`. Switching between Line and Tangent arc with a
  segment started (`Drawing::sync`) keeps the chain and anchors.
- The Line tool turns its next segment into a tangent arc without a tool change (`Drawing::arcing`,
  `Arcing`; `Drawing::current` then draws, previews and prompts as `Shape::TangentArc` from the
  chain's last point), then carries on with lines. A press on the last point dragged away is
  `Arcing::Dragged` (`ViewportState::arc_from_press` hovers the press position again at the drag's
  start, `Drawing::arc_from_press` takes it when the hover is the pending last point ending a line,
  arc or spline): the release places the arc's end, and a release back on the last point draws no arc
  and keeps the chain. The arc bends to the pointer's side of the line (`shapes::tangent_from`).
  `Command::ChainArc` toggles `Arcing::Toggled`, and the Tangent arc command (T) with a line chain
  holding a point (`Drawing::chains_lines`) runs it instead of switching tools (`ViewportState::arc_on_tangent_arc_key`, before
  the sketch bar takes the command); `Drawing::chain_arc` gates it, refused with
  `ChainArcError::NothingToArcFrom`. A drawn arc, a dragged arc's release, taking back or stepping back return to
  lines.
- Draw symmetrically about the selected line (`Command::DrawSymmetrically`, `symmetric_drawing.rs`)
  takes the one line or axis selected (`symmetric_drawing::chosen_line`, `NoLineSelected`
  otherwise), keeps it in `ViewportState::symmetry` for that sketch; run again it turns off, and it
  turns off itself when the sketch is no longer edited or the line no longer resolves (`Mirror::of`,
  worked out each frame in `track_drawing`). While on, `Drawing::draw_about` makes `Drawing::click` and
  `finish` pass each shape's transaction through `symmetric_drawing::mirrored`: `Sketch::mirror` of the
  new non-projected entities gives the image, appended to the same transaction labelled "Draw line
  symmetrically", so one undo takes both halves (`Drawing::click` stores that label in the chain step
  so taking back finds its segment as the newest undo step). The preview gains the reflection
  (`Mirror::add_image`). A shape that is its own image is drawn once.
- What a placed point may snap to is `Drawing::accept`; width points of slots and three-point
  rectangles never snap.
- The polygon side count (`MIN_SIDES` to `MAX_SIDES`) is kept until another document opens
  (`ViewportState::forget_document`); More sides and Fewer sides show only with Polygon. Typing
  `N sides` (`typed_point::sides`) sets it. Holding Shift with a polygon started freezes the preview
  and scrubs the count by one per `SCRUB_POINTS_PER_SIDE` of sideways travel (`Drawing::scrub_sides`).
- The degree of a control-point spline (`DrawnDegree`, `MIN_DEGREE` to `MAX_DEGREE`, cubic at start) is
  kept like the side count, and chosen before or while drawing: Raise and Lower the drawn degree
  (`Command::MoreDegree`, `FewerDegree`, Alt+`]` and Alt+`[`, in the Drawing aids menu and the
  palette; `Drawing::more_degree`, `fewer_degree`) or typing `N degree` (`typed_point::degree`,
  `Drawing::set_degree`) work only in the two control-point ways, open and closed
  (`DrawnDegreeError::NotAControlSpline` elsewhere) and refuse a degree outside the range in words.
  The prompt names the degree, and the points it still needs when it is not cubic. An open spline
  is `SplineKind::drawn(degree, points)`, which takes the most the placed points carry (Enter with
  three points at degree 5 draws a quadratic), so the preview rises through the degrees as points
  are placed; a closed one, drawn by its own way or by clicking the first point of an open one, is
  `SplineKind::drawn_loop(degree, points)` (`Drawing::spline_kind`), a closed spline needing one
  more point than its degree above degree three and otherwise taking the most its points carry
  (four points at degree 5 close as a cubic). Raise and Lower spline degree (above) change drawn
  splines afterwards, closed ones included.

## Ways of drawing a shape

- Line, rectangle, circle, polygon and slot each keep one tool with several ways (`ShapeMode`), so
  the ribbon and keymap stay small and a shape is found under its one key. Arcs stay separate tools under
  one Arc button, and Spline, Ellipse and Elliptical arc under one Curve button (`app-look.md`),
  since an ellipse is a curve of its own, not a way to draw another.
- Spline has four ways (`SplineMode`), fit points first and the default (the curve passes each placed
  point, which stays a point to constrain and dimension, spaced centripetally, `SplineKind::fit`),
  control points, and both closed, where Enter closes the loop. Clicking the first point closes either open way.
- Blend curve (`ShapeMode::Blend`, `ShapeModes::blend`: tangent G1 or curvature-continuous G2) and
  Offset (`ShapeMode::Offset`, `ShapeModes::offset`: three ways) keep theirs likewise; the modify
  tool reads the way each frame and its prompt leads with it.
- Running a tool's command while it is active steps to its next way, round to the first
  (`ShapeMode::next`), Line's two ways included; clicking
  its ribbon button only chooses the tool (`sketch_toolbar::partnered_tool_button` for compact
  buttons, `off_ribbon_tool` for off-ribbon tools). Every way is also its own command
  (`Command::ShapeMode`, id `sketch.<shape>.<way>`) in the palette, the arrow menu, the Draw
  group's menu and Sketch › Ways to draw shapes. Line's ways have no arrow beside its button
  (`sketch_toolbar::WAYS_OFF_RIBBON`; `request_invoked_way` still takes their commands): one there
  wraps the Modify group off the sketch bar's first row at the usual size
  (`interface_fit::the_sketch_bar_is_one_captioned_row_at_the_usual_size_and_names_every_button`).
  The canvas names the next way with the key (`ShapeMode::hint`) for every shape but Line, so
  Line's four key hints stay whole without a More keys chip (`a_short_list_of_keys_shows_whole_without_a_chip`);
  its prompt says which way it is drawing, and its button's hover names the next way.
- `SketchEditing` remembers the last way per shape (`ShapeModes`) while caditor runs, across
  sketches and documents; it is not a preference, as no tool state is.

## Projecting model geometry

- Project (`Tool::Project`, Alt+P, sketch bar Edit group) brings model geometry in: while active,
  `Context::projecting` draws bodies and other sketches as pickable background
  (`Presence::Projectable`) and `Pickable::is_available` lets their faces, edges, corners and curves
  be hovered; it also draws the shown principal axes and origin, shown datum axes and points, and
  coordinate-system axes (`Pickable::FrameAxis`) above the sketch (`Builder::projectable_references`).
  Hovering a projectable item previews its 2D projection live on the sketch plane
  (`projecting::preview`, wired through `ViewportState::projection_preview`). New projected curves
  honour `ActiveSketch::construction` (points stay points). A click or Activate runs
  `projecting::project` over `projections_of` (shared with a hole's Place by and the MCP server, which
  is why they take a `Surroundings`, not a `Model`, and fail with a typed `ProjectionError`): an edge, a corner,
  every boundary edge of a face not seen end-on, a curve or point of a sketch above it, a datum,
  coordinate-system (`ProjectionSource::FrameAxis`) or principal axis (a line spanning the shown
  bodies, `axis_reach`, or a point where it stands square to the sketch), a datum point or the
  origin, each one undoable transaction from the body's state at
  the sketch (`body_result_seen_by`). Geometry made later in the tree, a datum plane (Intersect takes
  it), a corner shared by two vertices of one name and anything already projected
  (`ProjectionSource::is_same_source`) are refused in words. The highlight commands step only
  through projectable items.
- Shift-click on a curve or point of another sketch (`projecting::project` with `whole`), or
  `Command::ProjectSketch` (no default key; palette, Modify group menu, Sketch › Modify geometry)
  on the highlighted or hovered curve of another sketch, else the one other sketch chosen in the
  tree (`projecting::sketch_to_project`), projects that whole sketch as one transaction
  (`projecting::project_sketch`, "Project 4 curves and 1 point of <sketch>"): every non-reference
  curve, construction included, and every lone point (`Sketch::free_points`), each through the same
  `add_projection` a click makes. Sources already projected are left out and an info notice says
  how many (`Projection::left_out`); all already projected, or a later sketch, is refused in words.
  While Trim, Extend or a gathering modify tool is active, Intersect body, Project every curve and
  Project the outline are offered but refused with "Finish or leave the <tool> tool first"
  (`projecting::ToolInTheWay`), not as outside a sketch.
- `Command::ProjectOutline` (no default key; palette, Modify group menu, Sketch › Modify geometry)
  projects the outer outline of the highlighted or hovered body, else the one body chosen in the
  tree (`projecting::body_to_project`), as seen square to the sketch, in one transaction
  (`projecting::outline_request`, "Project the outline of <body>"): `body_outline` gives every curve
  with its `ProjectionSource::BodyOutline`. The view only builds an `OutlineRequest` (sketch, body,
  its name, the sketch plane and the `Arc<FeatureResult>` the sketch sees) and sends
  `Action::Outline`; `Model` hands it to `outlining::Outlines`, which works the outline out on an
  `outline` thread through the kernel interrupt (`interruptible`, a cancel flag), so the window
  never waits and no body is refused for taking long. One outline runs at a time (the command is
  unavailable with `STILL_OUTLINING`). The status bar's activity (`outlining::activity`) shows a
  spinner, "Working out the outline of <body>…" and Cancel (`Command::CancelOutline`, palette and
  View › Background work too); Escape in the view cancels it first of all but the pick list and a
  queued action (`ViewportState::escape`). Cancelling, or a model switch, says "Stopped projecting
  the outline. Nothing was added.". The result is built into the transaction at arrival
  (`projecting::outline_projection`) and applied as one change, unless the revision moved meanwhile
  (`OutlineOutdated`, asking to project again); a panic on the thread is `OutlineCrashed`. The
  recompute that keeps it following, and the MCP server (`outline_projections`, no interrupt),
  have no budget either. Curves already projected are left out with a notice, all of them refused
  (`OutlineProjected`), a body the plane sees no outline of `NoOutline`.
- Intersect (`Tool::Intersect`, Alt+I; in Project's arrow menu, `sketch_toolbar::OFF_RIBBON`,
  `MODEL_GEOMETRY_TOOLS`) draws where the model crosses the sketch plane. It is a projecting tool
  (`Tool::projects`); `Context::intersecting` also offers shown datum planes and coordinate-system
  planes (`Pickable::FramePlane`, `ProjectionSource::FramePlane`) above the sketch and shown
  principal planes crossing it, previewing the 2D cut live on hover (`projecting::preview`). A click
  on a face adds the cut through that face
  (`section_curves`, filtered by the face's name; construction when `ActiveSketch::construction` is
  on), Shift-click or `Command::IntersectBody`
  (Shift+Space) the cut through its whole body, a click on a datum, coordinate-system or principal
  plane the line where it crosses the sketch as a construction line spanning the shown bodies
  (`datum_reach`). Each is one undoable transaction; a plane missing the face or body, a parallel
  plane, a later datum and cuts already drawn are refused in words.
- Keep the selected projections as ordinary curves (`Command::UnlinkProjection`, no default key;
  palette, Sketch › Modify geometry, the Modify group menu, the right-click menu while it applies;
  `sketch_tools::UnlinkChange`) takes every selected entity that has a `ProjectionSource` and, in
  one settled transaction ("Unlink Line 3", "Unlink 4 projections"), sends
  `Edit::SetSketchProjection` with no source for each, so it keeps its solved place, constraints
  and dimensions and stops following; points shared with a projection still linked stay projected
  (`document.md`). An info notice names what it no longer follows (`UnlinkChange::announcement`).
  Nothing projected selected is `NOTHING_TO_UNLINK`. Trim, extend and the sketch fillet go on
  refusing a linked projection; unlinking is never a side effect.
- Drawing tools project body corners and edges themselves when a point snaps to one (Snapping).
  Projected geometry is drawn in `ScenePalette::projected`, is never grabbed or dragged and follows
  its source on every recompute (`document.md`).

## Construction geometry and control polygons

- Construction makes the selected curves construction in one transaction
  (`sketch_tools::ConstructionChange`), ordinary when all already are; with no curve selected, or
  whenever a drawing or projecting tool is active (`Tool::draws`, `Tool::projects`), it switches
  drawing (`ActiveSketch::construction`): new curves are construction, points stay points. Entering
  a drawing tool clears any prior selection (`ViewportState::track_drawing`).
  Construction curves are dashed (`scene::curve_segments`) and coloured by constraint state like any
  curve, so dashes never carry a constraint state.
- Control-point splines (open or closed) and conics of the edited sketch show their control polygon
  (`scene::control_polygon`, `Sketch::spline_control_points`): dashed, in the curve's state colour,
  never picked. Fit-point splines show none. `Command::ToggleControlPolygons`
  (`ViewAids::control_polygons_hidden`, shown by default) hides them for the session.

## Constraint states without colour

- Each sketch entity has a `SketchState` (under or fully constrained, conflicting, redundant,
  failed, projected, background) drawn by the palette's `Look`. In high contrast the form says
  whether it can move: fully constrained, projected, redundant and conflicting curves are heavy
  (`heavy_curve_width`) with solid points; under-constrained curves are regular with hollow points
  (the point marker plus a smaller canvas-coloured `hole` marker). The standard palette draws every
  state in one form.
- The status pill names the sketch's problem (conflict and redundancy never share a sketch: a
  conflict fails the solve); in high contrast the involved constraint marks also get a frame
  (`annotations::frame_shapes`): solid for conflicting, dashed for redundant.

## Trim, extend, offset, mirror, patterns, gear, text, blend and sketch fillet

- `trimming.rs` and `modifying.rs` (a facade over `offsetting.rs`, `mirroring.rs`, `patterning.rs`,
  `filleting.rs`) hold the tools' UI state; geometry and constraint rules are the sketch's
  (`sketch.md`). Each frame the tool aims through the displayed sketch, previews the result and puts
  its words, or why not, where hover descriptions go. Every curve is Trim's target
  (`trimming::is_trimmable`); Extend takes the ends of lines, arcs, elliptical arcs and open splines
  (`trimming::ends_of`) and refuses whole ellipses and closed splines in words. The axes and collinear or co-circular overlaps
  cut and bound curves like any curve (`sketch.md`): the words name them and the preview highlights
  the overlapping curve; the axes themselves are never aimed at.
- A click acts at once, without a GPU pick: one transaction built by `reshape_sketch` from a working
  copy (the definition with the displayed positions), settled first. A refusal is a notice (or for a
  typed value the field's error) and the tool stays active.
- Trim's primary drag is a trim path: every piece the path crosses is trimmed on release in crossing
  order as one transaction, each found again by its middle on whichever curve now carries it after
  earlier splits; the swept path is drawn live in `preview.guides` (`TrimPath::trail`). Extend
  ignores drags.
- Offset works on the selected chains (`Sketch::offset_chains`, any number); with none, a click on a
  curve selects its chain, and the highlight commands step through offsettable curves so Space or
  Enter picks a chain from the keyboard. Escape lets go of the picked chain before leaving Offset
  (`Modifying::lets_go_of_selection`). The pointer's side (per chain) and the distance to the nearest
  chain choose side and distance, previewed live for every chain, a typed negative value flipping
  every side, committed by `Sketch::offset_each` as one transaction; the last committed distance is
  kept in `LastSizes::offset` while caditor runs, shown as the field placeholder and reused on an
  empty Enter. The words of an offset that
  includes an ellipse or spline end `offsetting::FREE_SPLINE` (several chains: that the splines
  among them will not follow), since its offset spline does not follow it (`sketch.md`). `OffsetMode`
  (one side, both sides with round ends, both with flat ends): the both ways put the distance on each
  side (pointer side irrelevant, a negative typed value its magnitude) as one "Offset curves to both
  sides" transaction (`Sketch::offset_both_sides`). The preview and its words are worked out off the
  UI thread (`offset_preview.rs`): each frame `Modifying::refresh` hands the chains, way, pointer,
  typed value and faceting to `OffsetPreview`, which starts a thread for a request unlike the one
  running (other chains or way, cancelling it) and otherwise lets the running one finish, the
  finished preview waking the UI, which then starts the newest request. Placement (side and
  distance, `Placement::of`) is worked out there too, so a frame does no search along a large
  spline. The last preview of the same chains and way stays shown meanwhile; with none yet the
  words read `offsetting::WORKING`. A click or Enter commits on the UI thread from the current
  placement, whatever the preview shows. The harness waits for an unheld preview after each frame
  and draws another (`OffsetPreview::awaits`), and a test can hold it (`OffsetPreview::hold`).
  Mirror copies the selection about the line or axis
  under the pointer (sketch lines win a tie with an axis), drawing a reference-axis guide in
  `preview.guides` while aimed at one.
- Mirror and both patterns select inside the tool, as Smart dimension picks: started with nothing
  selected (or once it empties) they gather (`Modifying::gathers`): a click on a sketch item toggles it
  (`ViewportState::gather_click`), a primary drag draws a box or lasso that adds, and the highlight
  commands step through the scene's pickables with Activate toggling. Enter moves Mirror on to its line
  and Circular pattern to its centre (`finish`, refused while nothing is selected); Rectangular
  pattern gathers throughout. Escape goes back from the line or centre to gathering (including when
  started with a pre-selection), then lets go of what was gathered (`Modifying::lets_go_of_selection`),
  then leaves the tool.
- Rectangular and Circular pattern (`Tool::RectangularPattern`, `CircularPattern`, `patterning.rs`;
  Mirror's arrow menu) repeat the selection (`sketch.md`, Patterns). While either is active the
  sketch pattern panel (`sketch_pattern_panel.rs`, a right-hand panel closing back to Select) holds
  a Shape segmented control switching between the two tools, the values as text fields and a
  Repeats row counting what is repeated; the values are `PatternSettings` in `Modifying`, kept
  while caditor runs, evaluated each frame by the panel (`PatternSettings::evaluate`: counts are
  whole numbers, spacings and angles `patterning::quantity` expressions with parameters, kept as
  typed, a field's problem on its row and "Mend the … first" in an error callout) into the `Spec`
  `Modifying::hover` hands the tool, which previews it live; the shown fields come from
  `PatternSettings::shown_fields` and their captions from `Wording` (Spacing reads Extent, Total
  angle Angle each way). Rectangular has a Distribution segmented control (`DISTRIBUTIONS`:
  Spacing or Extent, `caditor_sketch::Distribution`), then a group per `Direction` (an index into
  `PatternSettings`' list of `DirectionSettings`, one at first, any number added with Add a
  direction, every one but the first with a Remove button, later ones renumbering down): Direction
  N with its Remove, Count, Spacing, a Runs along row naming the chosen line (else "The angle
  below") with Choose a line and Use an angle for that direction, the Angle field while no line is
  chosen, Sides (`SIDES`: One side or Both sides) and, for one side, a Flip checkbox. Fields carry
  their direction (`PatternField::Count(Direction)`, its id keyed by both), as does each Sides
  control (`push_id` by direction, so the menus it falls back to in a narrow panel never share an
  id), and their problems name it ("the count of direction 2"). A later direction's angle left empty is square to the
  first (`square_to`), or square to its line (`Heading::Along` with `square`); the second starts
  empty, a third and later at 45° so they are not parallel to it. Sides, flips, the distribution and the circular
  `TurnKind` are kept in `PatternSettings` with the texts; the chosen lines are the tool
  session's, by direction (`Patterning::directions`, dropped when the line goes and renumbered
  with a removed direction). Choosing (`Patterning::pick_direction`,
  the button giving up focus so Escape reaches the view) stops gathering: a click on a line or
  axis (`mirroring::line_under`, as Mirror aims) or a highlighted one with Space or Enter
  (`steps_targets`, stepping axes then lines) sets it, and Escape stops choosing first. Circular
  has a Centre row (the chosen or selected centre named, with Use the origin), a Spread segmented
  control (`TurnKind`: Full, the default, `Spread::FullTurn` with no angle field; Angle, a Total
  angle from the original to the last copy, 360° still a full turn; Symmetric, an Angle each way
  as `Spread::Symmetric`) and Count, with an info callout giving the spread's `about`. Make the
  copies, or Enter in the view (`Patterning::finish`, which first takes a highlighted point as the
  centre or a highlighted line as the direction, and while a direction is being chosen does nothing
  more), makes one "Pattern geometry" transaction
  (`Patterning::make`); a sketch error shows in the panel's callout and the button stays disabled.
  There is no typed field. Circular first needs its centre: the one selected point no selected
  curve uses, else a point clicked or highlighted (origin included), shown highlighted until
  Escape lets it go.
- Copies are left out in either pattern (`sketch.md`, Patterns): `Patterning::left_out`, a set of
  `PatternCopy` kept for the tool session (a 0 step added to each when a direction is added, and
  those stepping along a removed direction dropped), of which the ones the current values have
  reach the spec (`Spec::leaving_out`), so a count lowered and raised again leaves the same copies
  out. Each frame `Patterning::hover` aims at the previewed copy, kept or left out, whose curves
  pass within `snap::CURVE_TOLERANCE` or points within `POINT_TOLERANCE` of the pointer
  (`copy_under`; Rectangular while no line is being chosen, Circular once the centre is chosen or
  selected and no point is under the pointer, so a click on a point still picks the centre). A
  click toggles it ahead of gathering (`Modifying::leave_out_aimed` in the view's click), the
  words beside the pointer saying which copy and what the click does; an item under a previewed
  copy is gathered by a box. The preview draws kept copies as before, left-out ones dashed in
  `trimmed_curve` with hollow points (`Preview::left_out`, `left_out_points`) and the aimed one
  widened in the hovered line colour (`aimed`, `aimed_points`), so neither state is told by
  colour alone. The panel's Copies row (`copies_row`) lists every copy and the original
  (disabled) as `widgets::instance_toggle`s named "Copy (2, 1)" (`patterning::copy_name`): a row
  per step of direction 2, farthest up first as drawn, each running along direction 1 the way it
  is drawn (`drawn_sign`, from the angle, distance and flip, resolving a chosen line or reference
  axis's actual direction on the sketch), a row per further combination after them, Circular one
  row by turn; hovering a copy toggle highlights that copy on the canvas
  (`Patterning::set_panel_aimed`). New directions seed their default spacing in the model's SI
  length unit (`PatternSettings::add_direction`). Every toggle is a Tab stop, so leaving out works
  from the keyboard; the row counts what is left out and offers Bring the copies back, and the
  label counts only the copies made.
- Pattern arrows (`sketch_pattern_arrows.rs`, `PatternArrows`, drawn in `Overlay::pattern_arrows`
  at the body value arrows' size and colours, `move_manipulator::Arrow`) stand on the sketch plane
  while either pattern previews (`Patterning::previewed`) and no line is being chosen: one per
  rectangular direction with a count of two or more (`PatternGrip::Distance`), from the middle of the
  repeated items' extent (`sketch_drag::extent_centre`) to that direction's last copy along
  `Sketch::heading_direction` (flipped by `reversed` and a negative distance), the foot moving
  `count - 1` times the spacing or once the extent; and for a circular pattern spread over an angle or
  symmetrically one turn arrow (`PatternGrip::Angle`) on the last copy (the positive side's) about
  the centre. A press on one starts `PrimaryDrag::PatternArrow` ahead of gathering
  (`PatternArrowDrag`, a line or the angle about the centre unwrapped past half a turn, in
  `step_for` steps or `turn_handles::STEP_DEGREES`, Ctrl free, the readout beside the pointer); each
  move writes the value as text into `PatternSettings` (`PatternArrowDrag::write`, the model's
  units), exactly as typing in the panel does, so the preview follows and nothing reaches the
  document until Make the copies, its one undoable transaction. A one-sided direction dragged back
  past the original flips its Flip instead of going below one step, a both-sided one and an angle
  each way stop at one step, a total angle stays within a turn either way (passing zero jumps to
  the other side). Escape mid-drag restores the text and flip (`PatternArrowDrag::cancel`). A value
  using a parameter is driven (`sketch_pattern_arrows::driven`): it does not drag and its hover names
  the parameter; otherwise the hover says what a drag changes. While hovered or dragged the arrow
  takes the hovered colour and the tool aims at no copy. Beside each arrow's tip (away from it on
  screen) a popup holds that grip's Count and distance or angle as captioned `live_value_field`s
  (`sketch_pattern_arrows::field_id`, the panel's texts, problems and hover words), kept while one
  has the focus even if the arrow goes (a count typed below two); a click on an arrow focuses its
  distance field (`field::ask_focus`). The arrows go with the tool.
- Tangent circle (`Tool::TangentCircle`, `tangent_circling.rs`; Offset's arrow menu) takes the
  lines, circles and arcs the new circle touches (`sketch.md`, Tangent circles): the one or two
  selected at start, then each one clicked or highlighted and chosen with Space or Enter (axes
  included; clicking a chosen curve lets it go, Escape lets go of the last). A third curve finishes it
  at once, as the circle whose centre is nearest the pointer (so the pointer inside or outside a
  triangle's sides picks its incircle or an excircle). With two chosen the typed-point field
  ("Radius") draws the circle of that radius nearest the pointer. One "Draw tangent circle"
  transaction.
- Spur gear (`Tool::Gear`, `gearing.rs`; Polygon's arrow menu) draws an involute gear outline, a
  pair of meshing gears or a roller chain sprocket (`sketch.md`, Spur gears). While active, the Spur
  gear panel (`gear_panel.rs`, a right-hand panel closing back to Select) opens with a segmented
  control for the `GearKind` (Single gear, Gear pair, Sprocket) and holds that kind's fields
  (`GearKind::fields`): Module, Teeth, Pressure angle, Profile shift, Root fillet, Backlash, Bore
  and Rotation for a gear,
  with Meshing teeth, Meshing bore and Direction (of the second gear's centre from the first's, 0°
  to the right) for a pair, and a Chain combo (`ChainSize::ALL`) with Teeth, Bore and Rotation for a
  sprocket (teeth from `MIN_SPROCKET_TEETH`). They are text fields
  (`patterning::quantity`: units and expressions with parameters), kept in `Modifying`
  (`GearSettings`, which evaluates the shown fields into a `Part`) while caditor runs, and the panel
  lists the derived diameters or the refusal. The pointer previews the wheels (`Wheel`) on the point
  under it (origin included) or where it is, a pair's second gear along the Direction from the first; a click
  draws them there; Enter or the panel's primary button draws at the one selected point, else the
  origin; Space or Enter on a highlighted point draws there. One "Draw spur gear", "Draw gear pair" or
  "Draw sprocket" transaction (`Part::transaction`). A single gear is stored (`Part::Gear(Spur)`:
  the numbers for the preview and the panel's diameters, and the `Gear` of typed expressions;
  `Sketch::add_stored_gear` puts it on its centre, a new point `Coincident` with the origin when
  that is the origin), a pair is two stored gears (`Part::Pair(StoredPair)`: the driver as a
  `Spur`, the numbers placing the partner as a `GearPair` and the meshing `Gear` template;
  `Sketch::add_stored_pair`), so editing the first gear or a parameter either uses regenerates
  both, and a sprocket is one stored `Gear` (`Part::Sprocket(StoredSprocket)`: the `Sprocket`
  numbers, the turn and the `Gear::sprocket` of typed expressions, put on its centre by
  `Sketch::add_stored_gear` as a gear is).
- Gear and Text aim at their centre or anchor through `centre_aim.rs` (`Aim::under`): the snap
  resolver a drawn point uses (`snap::resolve_inferring`, `Accept::Anything`, the displayed
  sketch's `SnapIndex` and the Sketching inferences, `CentreSnapping`), a sketch point taken as the
  point itself (`Aim::Point`), any other target (an axis or curve, a middle, a crossing, a quadrant,
  an outline's centre; `Aim::Snapped`) placed as a new point joined by the target's own
  constraints (`Target::joins`, `Aim::placed_in`) in the tool's one transaction, so a gear clicked
  on the x axis is `Coincident` with it. Ctrl or snapping off (`CentreSnapping::points_only`) take
  points alone, as these tools always did. The label names the target ("centred on the midpoint of
  Line 3"), the preview lights its entities.
- Started with one gear selected (`GearSettings::begin`), or opened by double-clicking a gear in
  Select (`ViewportState::edit_sketch_item`) or choosing "Edit gear" in the sketch context menu,
  the tool edits it: the panel loads its
  values (`GearSettings::load`, expressions shown with parameter names, an empty bore as empty),
  hides the kind choice, the canvas previews the updated gear live at its centre while leaving
  clicks inert, and the primary button "Update Gear N" applies one "Edit spur gear" `SetSketchGear`
  keeping the centre (a selected sprocket
  opens as `GearKind::Sprocket` with its Chain and Teeth, Bore and Rotation, "Update Sprocket N",
  and applies one "Edit sprocket", `gearing::update_sprocket`); "Draw a new gear
  instead" drops the edit. New gears seed default module and root fillet in the model's SI length
  unit. A first gear with partners says which mesh with it and follow its
  values; a meshing gear opens as `GearKind::Meshing` with only Meshing teeth, Meshing bore and
  Direction, evaluated against its driver's values (`PartProblem::DriverBroken` when they cannot
  be worked out) as a `Part::Pair` whose update is `gearing::update_meshing`. A gear is drawn, picked and selected as one `SketchShape` under its id
  (`scene::SketchShapes`: its pieces and bore solid, its four circles dashed, coloured by its
  centre's state), kept by the selection while the sketch has it (`Pickable::is_available`),
  included in box/lasso selection, Select all and Move/Rotate/Scale (`sketch_drag.rs`),
  deleted with Delete through `remove_sketch_items` (a first gear takes its meshing gears) and
  dragged by its centre (`Grab::of` takes the gear's id and moves its centre; a pair moves together, the
  solver holding the distance).
- Text (`Tool::Text`, `texting.rs`; Polygon's arrow menu, the palette's "Write or edit sketch
  text") writes text of one or several lines (`sketch.md`, Text). While active the Text panel
  (`text_panel.rs`, a right-hand panel closing back to Select) holds a multi-line Text field
  (Enter starts a line; `\r` from a paste is normalised to `\n` when evaluated), Height (seeded in
  the model's SI length unit) and Angle
  fields, an Align segmented control (Left, Centre, Right: `widgets::segmented`) and Bold and
  Italic checkboxes, kept in `Modifying` (`TextSettings`) while caditor runs; Height and Angle are
  `patterning::quantity` fields kept as typed expressions, Text is checked by
  `Text::check_content`, labels show a text's lines joined by " / ", and the panel names letters Inter lacks in a warning callout. Placing
  works as the gear's does: the letters preview on the point under the pointer (origin included) or
  where it is, a click writes there (a new point when free, a new point `Coincident` with the origin
  there), Enter or the panel's primary button writes at the one selected point, else the origin. One
  "Draw text" transaction through `reshape_sketch`.
- Started with one text selected (`TextSettings::begin`), or opened by double-clicking text in
  Select (`ViewportState::edit_sketch_item`) or choosing "Edit text" in the sketch context menu,
  the tool edits it: the panel loads its
  values (`TextSettings::load`, expressions shown with parameter names), the canvas previews the
  updated letters live at their anchor while leaving clicks inert, and the primary button "Update
  Text N" applies one "Edit text" `SetSketchText`
  keeping the anchor; "Write new text instead" drops the edit. A text is drawn, picked and selected
  as one `SketchShape` under its id (`scene::SketchShapes`, coloured by its anchor's state), kept by
  the selection while the sketch has it (`Pickable::is_available`), included in box/lasso selection,
  Select all and Move/Rotate/Scale (`sketch_drag.rs`), deleted with Delete through
  `remove_sketch_items`, and dragged by its anchor (`Grab::of` takes the text's id and moves its anchor).
- Blend curve (`Tool::BlendCurve`, `blend_curving.rs`; Alt+Shift+B, Offset's arrow menu) joins two
  curve ends with a spline (`sketch.md`, Blend curves). It takes the end of a line, arc or spline
  (projected included) nearest the pointer on the curve under it, or a selected point ending exactly
  one curve; the highlight commands step through every such end and Space or Enter chooses. Clicking
  the chosen end again lets it go, Escape lets go of the highlight and then the end. With one end
  chosen, the second previews the spline live, kept by its pair of ends and the `SketchVersion` of
  the displayed sketch so a moved point previews anew; a click or Activate draws it in one
  "Draw blend curve" transaction.
- Sketch fillet is named so to keep it apart from the model's Fillet. It first takes its corners:
  started with a selection, every selected point that is a corner (`Sketch::corner_at`) and every
  corner where two selected lines, arcs, elliptical arcs or open splines meet (`Sketch::fillet_corners`),
  duplicates dropped (`filleting::gathered`), the words saying how many were left out with the first
  one's reason; two selected curves meeting at no corner make one where they cross or would meet
  (`filleting::Aim::Crossing`, `Sketch::crossing_picks`); else the curve end under the pointer. A
  click on a line, arc, circle or elliptical arc away from a corner picks it as the first curve and a click on a
  second chooses the corner where they cross or would meet (`Sketch::join_at_crossing` on a copy,
  kept in `Filleting::joined` by the `SketchVersion` of the displayed sketch (feature, document
  revision, evaluation and displayed-sketch generations) and by the aims, a crossing aim by its
  `CrossingPlan`: which crossing and which ends move, so a pointer moving along the second curve
  copies the sketch again only when the kept side changes). Clicking another unchosen corner while
  at least one corner is already chosen (`Filleting::add_hover`), or pressing Space on a highlighted
  corner, adds it to the batch. Then the pointer sets the radius through the first corner
  (`radius_through`), previewed on all with the trimmed-away corner stubs drawn dashed in
  `Preview::removed` (`corner_stubs`), and a click, typed value or Enter rounds all in
  one transaction ("Fillet corners" when several), each corner found again by its point on the working
  copy as earlier ones change it; chosen corners clear after each fillet. The last value committed is
  kept per cut while caditor runs (`Modifying`, `LastSizes`): it is the field's placeholder and Enter
  on an empty field, or with the field closed and corners chosen, reuses it; with none kept, Enter
  rounds at the pointer.
- Sketch chamfer (`Tool::Chamfer`) is the same tool cutting the corner (`filleting::CornerCut`): the
  pointer sets one distance for both sides (`distance_through`) and the field "Chamfer" reads `5`
  (both curves), `5, 3` (a distance on each, in the corner's curve order) or `5 < 45` (a distance on
  the first curve and the cut's angle from it) as a `ChamferSize` (`sketch.md`). It is in
  Sketch fillet's arrow menu beside the settings panel (`sketch_toolbar::CORNER_TOOLS`), and a compact
  button beside it in a narrower window.
- Tools without a button (`sketch_toolbar::OFF_RIBBON`) sit in the arrow menu beside a partner's
  compact button (`sketch_toolbar::Partners`, `widgets::arrow_button`): Offset with
  Tangent circle and Blend curve (`CURVE_FROM_GEOMETRY_TOOLS`), Mirror with both patterns
  (`COPYING_TOOLS`), Project with Intersect (`MODEL_GEOMETRY_TOOLS`). The arrow takes the accent
  colour while any is active, and its hover lists the tools inside (`app-look.md`).
- Offset, Sketch fillet and Sketch chamfer take a typed value in the point field: the preview follows
  while it parses, Enter commits the expression as typed (parameters included) and an error keeps the
  field open. A negative offset goes to the other side, so the keyboard alone does it.
- With any of these tools active the highlight commands step through that tool's targets instead of
  the scene's pickables (`app-input.md`), and Activate or Enter acts on the highlighted one.

## Snapping

- `snap.rs` runs on the UI thread against the displayed sketch in screen space. Priority: the shape's
  pending point; points and the origin within `POINT_TOLERANCE`; then, where any snap is accepted and
  within the same tolerance, the middle of a line, arc or elliptical arc (`Target::Midpoint`), the
  centre of a closed outline (`Target::Centre`), the crossing of two of the up to
  `MAX_CROSSING_CURVES` eligible curves nearest the pointer, axes included (`Target::Intersection`,
  `Sketch::curve_crossings`), quadrants of a circle or arc (`Target::Quadrant`) and ellipse axis ends
  (`Target::AxisEnd`); then lines, circles, arcs, splines and axes within `CURVE_TOLERANCE`,
  projecting onto the curve; a drawn curve wins a tie with an axis it runs along (`snap::curves`
  lists the axes last), so a line ending on a rectangle's side that lies on the x axis is held to the
  side rather than to the axis, where its end would be ringed as an open end. A point, middle, crossing or quadrant lying on that curve (`lies_on`,
  within `LYING_ON_CURVE` on screen) pulls from `POINT_PULL_ALONG_CURVE`, twice the point
  tolerance, so sliding along an axis or line onto the origin or a line's end lands on it rather
  than beside it. A snapped point gets a `Coincident` with its target (both curves at a
  crossing), a `Midpoint` for a middle, a `Symmetric` of two opposite corners about it for a centre
  (a `Centroid` of the corners, or of the sides with an arc among them, for an odd outline's), and for a quadrant a `Coincident` plus a horizontal or vertical points constraint with the centre.
  A major axis end is held by a `Symmetric` of the axis point and the new point about the centre; a
  minor axis end by a `Coincident` with the ellipse plus `OnMinorAxis`, so it follows the axis as
  the ellipse turns.
- Snapping visits only the entities near the pointer through `SnapIndex` (`snap_index.rs`), built
  from the displayed sketch the first time a drawing tool or a grab asks for it and kept beside it
  (`DisplayedSketches::snap_index`, `Model::displayed_snap_index`, dropped with the bounds memo: on
  `forget` and whenever a dragged sketch is shown or stops being shown, so a drag builds one per
  solved sketch it shows). It holds each entity's sketch-plane bounds, padded by `BOUND_SLACK`, in
  a uniform grid of about one cell per entity (a line's ends, a circle's or arc's whole circle, an
  ellipse's exact box, a spline's control points while its weights are positive; an entity with no
  bounds, or covering more than `WIDEST_ITEM_CELLS` cells, is visited by every query), every centre
  `snap::outline_centres` finds with the pieces and corners that drop it when they move (so no
  outline search runs per hover), and the lines and the arcs ending at each point, sorted by point
  then id. `EndingAt` answers from those lists (each found entity checked against the sketch) for
  the lines a hovered point acquires (`Acquired::note`) and the arc a line started on a point is
  rounded from (`drawing::round_under`), so either costs the entities at that point; it walks the
  sketch only without an index that fits it. `Scope::around` takes discs
  on screen, asks the screen for the sketch-plane box holding each one's preimage
  (`Screen::reach_on_sketch`; `SketchScreen` unprojects the corners of the square round the disc,
  exact because a perspective or parallel map takes a square lying wholly on the plane's side of
  the horizon onto the convex quadrilateral of its corners' images), and lists the entities and
  centres in the cells it touches in id order, so the candidates and their ties are the whole
  walk's. Every candidate a snap measures lies on its entity, so an entity whose bounds miss the
  box is never within reach: resolve and held take one disc of `SCOPE_REACH` (the crossing
  search's `NEAR_CURVE_PIXELS`, at least every pull), the tangent snaps and `point_within` their
  tolerance, `nearest_moved` each moved point's own reach. The scope is the whole sketch without
  an index, with one built for another sketch (`SnapIndex::fits`: entity count and `next_id`), when
  a corner's ray misses the plane or lands beyond `MAX_LENGTH` (the disc reaches the horizon), and
  when the box covers more than `MOST_COVERED_SHARE` of the cells. Tests in `snap_index.rs` and
  `drawing.rs` compare every snap, the nearest lines and a line end's whole placement with and
  without the index over seven views (one near the horizon, one from under the plane, one
  parallel) and degenerate sketches, and bound the entities visited and points projected on
  `viewport::timing::large_sketch` (73,000 entities): a hover visits about 40, a drag of 40 points
  about 400, the nearest lines about 500, and a disc reaching the horizon the whole sketch; the lines
  and arcs ending at a point are looked up among at most two entities there on that sketch as on
  a small one, and found as the walk finds them.
- A line's end within `POINT_TOLERANCE` of where a line from its start would touch a circle, arc,
  ellipse or elliptical arc (`snap::tangents_from`) lands there (`Target::Tangent`): a `Coincident` and
  a `Tangent`. It wins over curve snaps, not over point-like ones (`Target::is_point_like`). A line
  starting on a circle or arc, and the first side of a three-point rectangle or a polygon drawn by its
  side, is offered the tangent direction there (`Direction::Tangent`).
- An outline has a centre when its lines and arcs join end to end into one closed loop (ends within
  `JOINED_CORNER_TOLERANCE` of the sketch's extent, each corner meeting exactly one other piece, at
  most `MAX_OUTLINE_LINES` pieces) of an even count whose opposite corners share one midpoint and
  whose opposite pieces are both lines or both arcs of one radius with centres mirrored about it
  (rectangle, parallelogram, even regular polygon, slot, rounded rectangle); a third piece at a corner
  breaks the loop. An odd loop has the mean of its sides' middles as centre (`Target::Centroid`;
  none for a loop of no area, measured through its corners and side middles): for lines alone that
  is the centre of the corners, held by a `Centroid` of the corner points; with an arc among them
  the arc's middle pulls it toward the bulge, held by a `Centroid` of the pieces themselves (each
  taken at its middle). The members are found again from the target's piece
  (`snap::centroid_members`), so `Target` stays `Copy`. The middle of the sides was chosen over the
  centroid of the enclosed area because the solver holds it with the arcs' middles and no new
  equation kind, and it is the corners' centre for straight sides. A loop with a piece or corner
  moving in a drag offers no centre.
- `Accept` keeps every shown snap a constraint that already holds: a circle's rim takes points
  (constrained `Coincident`) and, for a centre-and-point circle while tangent inference is on,
  snaps tangent to sketch curves (`snap::circle_tangents_from`) and body edges
  (`BodySnaps::edge_tangent`, projecting the edge), constrained `Tangent`;
  an arc's end takes points on its circle and where it crosses other curves
  (`Sketch::circle_crossings`) and the axes.
- A line end (and the second point of either straight slot, of a three-point rectangle's first side
  and of a polygon's side) within `ALIGN_TOLERANCE` of a direction from its start on screen, or
  within `ALIGN_ANGLE_DEGREES` while no further than `MOST_ALIGN_PULL`, takes it exactly
  (`Snap::Aligned`), so a long line's end is never dragged further from the pointer than a point
  snap reaches. Horizontal and vertical win whenever either applies;
  otherwise parallel or perpendicular to one of the `NEARBY_LINES` lines nearest on screen
  (construction included, `drawing::guides`, which keeps them in one pass over the lines the snap
  index finds within `NEARBY_REACH` of the pointer or the start, and those ending at the point
  continued from, through a sorted list of that many, a tie kept to the earlier line, a line skipped once its screen box lies clearly farther than the last kept, `drawing::nearest_lines`).
  A line shorter than `MIN_REFERENCED_LENGTH` on screen or further than `NEARBY_REACH` from both the
  pointer and the start is never a reference (the line continued from always is), so a traced
  outline of thousands of short pieces offers no direction to each of them. A line is never inferred parallel to a line through its
  start point; perpendicular is offered. An arc's start (and an arc slot's ends), a polygon's corner
  from its centre and each spline control point from the one before take horizontal or vertical the
  same way (`Drawing::levelled_from`, `LEVEL_AND_UPRIGHT` only, `Direction::between`).
- A line end (the Line tool only) placed free or on a direction, with no track, within
  `EQUAL_LENGTH_TOLERANCE` on screen of the length of one of the same `NEARBY_LINES` lines (the
  one the line continues from included) moves along its own ray to exactly that length
  (`drawing::as_long_as_nearby`, `Placement::equal_to`), the nearest line on screen winning over
  the closest length; it commits an `Equal` with that line, the label adds "equal length to" it and
  the line is highlighted as a direction's reference is. Geometry snaps, tracks and the grid win
  over it, and a locked length or heading, a typed point, Ctrl and Alt skip it, so a typed length
  is never changed. Arcs, circles and the other shapes' sides infer no equal size.
- Geometry snaps win over a direction, which joins only where compatible (`Snap::AlignedOn`): a point
  snap keeps a direction that already holds (`HELD_TOLERANCE`) and never moves the point; a curve snap
  moves to where the direction's ray crosses the curve, within `ALIGNED_CROSSING_TOLERANCE`. Typed
  points never align, and a locked heading (`app-input.md`) replaces every snap.
- Every point-like sketch target the hover snapped to is acquired (`tracking::Acquired`, newest
  first, at most `MAX_ACQUIRED_POINTS`): a point or the origin, the middle of a line, arc or
  elliptical arc, a crossing of two curves, an outline's centre (`Centre`, `Centroid`), a quadrant
  and an ellipse's axis end, each kept as its `Target` with where it lay (`Anchor`), which tells
  the two crossings of one pair apart (`Target::has_several_places`). Minor axis ends carry the
  specific `EllipseEnd` they refer to.
  So are the centre of a circle, arc or ellipse whose rim, middle, quadrant, axis end or centre was
  hovered and the lines ending at a hovered point (`MAX_ACQUIRED_LINES`). Kept across tools within
  one sketch; `Acquired::retain` drops an anchor once an entity defining it is gone
  (`Target::involved`) and moves a several-placed one to where it lies now. While drawing, a hovered
  body corner, edge middle or round edge centre is acquired too (`Acquired::note_body`, as its
  `Target::Body`), and so is the centre of a round body edge whose middle or any point was hovered
  (`BodySnaps::centre_of`); a grab acquires them the same way from its landing (`Grab::follow`). A
  body anchor is found each frame from its source's outline (`BodySnaps::position`, constant time,
  so the per-frame cost stays that of the at most `MAX_ACQUIRED_POINTS` anchors) and is dropped when
  the cache is rebuilt (`Acquired::keep_bodies` from `Drawing::use_bodies`), as its `BodyTarget`
  names an older generation; a grab keeps the cache it began with (`Grab::snapping_to_bodies`), so
  its anchors stay valid for the whole drag.
- Each frame an anchor is found again where it lies now (`snap::position_of`: the crossing nearest
  where it was; an odd outline's centroid by the outline search from its first
  piece). One moving in a drag (touching the ignored entities, or an odd outline with a moving
  piece) or placed by the shape in progress (`own`) draws no track.
  Where any snap is accepted, a placed point within `TRACK_TOLERANCE` of the horizontal or vertical
  through an anchor (at least `MIN_TRACK_LENGTH` away) lands on it (`Tracks`), both at once where
  they cross. A track joins a curve snap where it crosses the curve (never along a line it runs on)
  and a line's direction where they cross, within `ALIGNED_CROSSING_TOLERANCE` (`tracking.rs`);
  point snaps never take one. A body edge is crossed the same way, by a track or a direction where
  the ray meets the edge's path (`BodySnaps::crossing_along`, `Path::crossings`: exact for lines
  and arcs, on the sampled path for splines and ellipses as the edge snap itself is), so the point
  lands there with the `Coincident` on the projected edge and the track's or direction's
  constraint.
- Every track holds the placed point at its anchor (`Track::constraint`): the anchor's
  `Target::point_target` (`sketch.md`, point targets: a point, a middle, a crossing, the two
  opposite corners of a `Centre` or the members of a `Centroid`, a quadrant, an ellipse's far
  major or nearer minor end) in `HorizontalPoints` or `VerticalPoints`, so the point follows the
  middle, crossing or centre when its geometry moves, with no construction point left in the
  sketch. A body anchor has no point target until the drawing's transaction projects it:
  `Draft::tracked` projects the corner or edge (`Draft::body_through`, reusing the sketch's
  existing projection or one the shape already made) and holds the point to the projected corner,
  the projected circle's centre or the middle of the projected edge (`Track::holding`) in the
  shape's own transaction, so one undo takes both. A grab's release does the same in the drag's
  settle transaction (`Join::tracks`, Dragging). The label names held tracks first (a body
  anchor as "a corner of", "the middle of an edge of" or "the centre of a round edge of" its body,
  `BodySnaps::anchor_words`) and ends `NOT_KEPT_THERE` when a track's anchor has no target (none
  does today). Where two tracks of one kind coincide (a right quadrant level with its
  centre), a held one wins, then one through a sketch point, the simpler constraint (`prefers`,
  within `TIED_OFFSET`). The canvas marks them H or V on the point (and on a target that is a
  sketch point); `OnDirection` is `GlyphKind::Through` (a slanted stroke through a ring) and
  `Centroid` `GlyphKind::Centre` (a triangle round a dot).
- An anchor also tracks along each acquired line's direction and square to it (`Axis::Slanted`),
  never along a line through the anchor itself nor where the direction is level or upright, and the
  middle of a line tracks square to that line (`bisector`, labelled "on the perpendicular bisector
  of"; for a level or upright line it is the upright or level track). A slanted track holds the
  point by `OnDirection` along or square to its line through the anchor's target; crossing a
  horizontal or vertical track, both hold. An acquired line extends past its ends: after curves, the pointer within
  `CURVE_TOLERANCE` of its infinite carrier snaps to it (`Target::Extension`, a `Coincident` on the
  line, which the solver treats as infinite); directions and tracks join it as they do a curve.
- Each kind of constraint drawing infers can be turned off in Preferences › Sketching
  (`inference.rs`: `Inference`, a set `Inferences` that is on for every kind unless stored off;
  `Sketching::inferred`, set on the `Drawing` every frame, `Drawing::infer`). A kind is the
  direction guides horizontal, vertical, parallel, perpendicular and tangent
  (`Inferences::allows_direction`; tangent also covers a line end touching a round), a line's equal
  length (`as_long_as_nearby`), the targets a
  point snaps to (`Inferences::allows_target`: coincident for a point and a body corner, on a curve
  for curves, axes, extensions and body edges, midpoint, centre for an outline's centre and a round
  edge's centre, intersection, quadrant with ellipse axis ends) and the tracks. A disabled kind is
  filtered where candidates are chosen, never afterwards, so the next candidate takes over
  (`snap::nearest_within`, `BodyPart::takes`, `drawing::guides`, `level_and_upright`, the tangent
  touch and the tracks in `Drawing::place`, `level_on_grid`); the preview, the label and the
  constraints committed all read the one placement, so they agree. A shape's own structure (a
  chain's joins, a rectangle's level sides, a typed value, Alt's held snap beyond these filters) is
  not an inference. Drags and grabs take the same set (`Grab::inferring`, handed to `tracking::land`
  and `snap::nearest_moved`; an unticked tracks kind leaves a grab no tracks), and the
  dimension-from-datum and Constrain automatically panels are unaffected.
- Snap to the grid (`Command::ToggleGridSnapping`, off by default, session-only in
  `ViewportState::grid_snapping`, starting as Preferences say) places a point no target, direction or track took on the nearest
  crossing of the grid's current level (`ViewportState::snap_grid_spacing`, handed to
  `Drawing::snap_to_grid`) within `POINT_TOLERANCE`; the point stays free, labelled "On the grid"
  (`Snap::Grid`). A Select drag uses the same fallback for its handle when no geometry or track
  takes it. The grid draws three levels, 1, 10 and 100 times `grid_minor_spacing`, each
  fading in as its cells grow past 4 points and drawn in full from 16; the current level
  (`caditor_render::grid_snap_spacing`) is the finest drawn in full, else the coarsest, and cells
  are measured on screen at the view's target. The finer lines still fading in are never snapped
  to; coarser levels lie on the current one's crossings. The canvas label ("Grid 10 mm",
  `LengthUnit::grid_text`) names the same spacing.
- Holding Alt while drawing or dragging holds the snap (`snap::held`, `Hold`, `Drawing::hold_snap`,
  ahead of directions, tracks and the toggles): the point lands on the nearest crossing of the same
  current level, grid snapping on or not, unless a snappable entity lies no further on screen. Point-like targets pull
  from `HELD_POINT_PULL` (three times the hover tolerance), then curves and extensions from
  `HELD_CURVE_PULL`. A curve snap can move to the grid crossing nearest its foot if it lies on the
  curve, satisfies the tool's placement restrictions, and is at least as close on screen as the
  free grid snap. Targets keep their constraints; a grid crossing is free and, for points that align or level
  from a start (`aligned_from`, `levelled_from`), exactly level or upright with it takes Horizontal or
  Vertical. Width points never snap, typed points are untouched, and with the grid hidden only
  entities are taken. Body items pull too (`Lookup::bodies`, none for a tangent arc's start or a
  circle's rim drag): corners, middles and centres after point-like sketch targets
  (`BodySnaps::point_within`), body edges after sketch curves (`BodySnaps::edge_within`), an edge
  moving to the grid crossing nearest its foot when that lies on it (`BodySnaps::foot`).
- While a drawing tool draws, the shown bodies standing at the sketch (`Evaluation::body_state_seen_by`;
  later or hidden bodies left out) are snapped to too (`body_snap.rs`, `Target::Body`): corners, edge
  middles projecting to a line or arc, round edge centres, and any point on an edge, each matched where
  it projects onto the sketch plane as Project would draw it. Every item of a shown body is offered,
  hidden or not (a hidden corner projects where its hider is, and an occlusion test per hover costs
  more than it saves). Where two project to one place the one nearer the sketch plane wins
  (`BodySnaps` keeps candidates sorted by depth). Priority: point-like sketch targets, body corners,
  middles and centres, sketch curves, body edges. `Accept::Points` takes body corners and centres
  only, `OnCircle` none, nor does a tangent arc's start; body corners, edge middles and round edge
  centres are acquired for tracks and body edges are crossed by directions and tracks (above).
- The midway between the two body corners or round edge centres acquired last
  (`Acquired::body_pair`, the two newest `Target::Body` anchors of a natural point,
  `BodyPart::is_natural_point`: the points Measure's Midpoint takes) is a point-like target of its
  own (`Target::BodyMidway`, `BodySnaps::midway_within`) after body corners, middles and centres
  and before sketch curves, within `POINT_TOLERANCE` (`HELD_POINT_PULL` with Alt, limited by the
  grid crossing), for `Accept::Anything` and `Points` while the Midpoint inference is on, never
  when the two project to one place (`BodySnaps::midway_position`). So it appears only where the
  pointer goes after passing over two such items, as other CADs' midpoint between two points, and
  a hover over everything else offers nothing new. Labelled "Midway between a corner of … and the
  centre of a round edge of …" ("two corners of …", "the centres of two round edges of …" for a
  like pair, `BodySnaps::midway_label`), drawn with a guide between the two items
  (`Drawing::midway_guide`, and the grab preview), never itself acquired. A grab lands on it the
  same way (`tracking::onto_body`, `land`).
- A point landing on a body item projects that vertex or edge in the shape's own transaction
  (`Draft::projection` through `TransactionBuilder::add_projected`: the same fixed geometry and stable
  `ProjectionSource` Project makes, or the existing projection, once per shape) and joins it:
  `Coincident` with the projected corner or round edge's centre, `Midpoint` on the projected edge,
  `Coincident` on it; where a shape uses a target point itself (a circle through it, a polygon's side
  middle) it uses the projected point. A point landing on the midway projects a point from
  `ProjectionSource::Midway` naming both items (`BodySnaps::midway_source`, `Draft::midway_point`,
  reusing an existing one, `document.md`) and is `Coincident` with it; a grab sends it as a
  `BodyJoin` of a projected point (`Grab::midway_join`). One undo takes the drawing and its
  projections away together.
  Candidates come from `BodySnaps`, a cache per sketch session of corners (one sharing its name with
  another vertex is left out, as Project refuses it) and non-seam edges, held in `ViewportState`
  behind an `Arc`, rebuilt only when the edited sketch, its plane or the result `Arc` of a drawn body
  (`visibility::Drawn`, so one isolation leaves out gives no snap) changes (`Basis`), and shared with `Drawing` (`Drawing::use_bodies`), a grab and the constraint
  offers. A placement made from an older cache (its `generation`) lands free.
  Each body keeps the sketch-plane bounds of its items and each arc or spline edge its own
  (`Bounds`, built with the cache); a scan (`point_within`, `edge_within`) first projects a bound's four corners and
  skips what lies further than the tolerance from the pointer in the box they span on screen, exact
  because a perspective view maps a rectangle wholly in front of the camera inside the hull of its
  corners. A bound with a corner behind the near plane is scanned whole, so the picks equal those of
  a scan of every item (`bounded_body_scans_pick_what_the_whole_scan_picks_even_near_the_horizon`).
- With Select or Smart dimension, a body item is picked as a sketch item is
  (`ViewportState::body_hover`, `Pickable::BodyItem` with the edited sketch, the body and a stable
  `BodyItem`: a corner by its `VertexName`, a round edge's centre or an edge by its `EdgeName`, so a
  pick survives a cache rebuild): where the GPU hover is no sketch point, the nearest body corner or
  round-edge centre within `POINT_TOLERANCE` is hovered, else, where no sketch curve either, the
  nearest body edge; drawn by `ViewportState::body_preview`, available only while that sketch is
  edited. The highlight commands reach them after the scene's pickables
  (`ViewportState::steppable_body_items` from `BodySnaps::steppable`: corners and round-edge
  centres, then edges, each place or path once, the one nearer the sketch plane kept), the
  highlighted one drawn by `body_preview` as a hovered one and kept while the cache holds it;
  Activate picks it as a click would and Show the context menu opens at it
  (`ViewportState::body_item_on_screen`). `body_picks::Staged` turns picked sketch entities and body items into one sketch: each body
  item is projected through a throwaway transaction (`add_projected`, reusing the sketch's existing
  projection of that source or one already staged), its entities inserted into clones of the
  definition and displayed sketch as projected; staged ids are those the real transaction allocates,
  since a sketch's ids come from its counter in order. Smart dimension (`dimensioning::dimension`,
  `Staged::names`) and the constraint offers (`ConstraintOffers`, whose basis holds the body picks and
  the cache's generation) work on that sketch, and `sketch_tools::add_constraints` adds the staged
  `Projections` first in the constraint's own transaction, so one undo removes both. Staged projected
  entities count as determined for the reference rule. A body item whose source left the cache is
  refused naming its body (`Unstaged::Gone`).
- Preview curves are faceted like the sketch's (`Drawing::preview` and `Trimming::preview` take the
  scene's `Faceting`); the snap target, a direction's reference line and each track's anchor (its
  point, or the curves its middle, crossing or quadrant lies on) (`Drawing::snap_entities`) replace
  the GPU hover while a drawing tool is active. An outline's centre, hovered or a track's anchor,
  shows every piece of its loop, and for `Centre` the two corners its `Symmetric` holds, since
  `Target` names only the piece the outline search started from: `ShownOutlines` finds the loop
  again from that piece (`snap::outline_through`) when the centre starts being shown and keeps it
  while it stays shown, so `Target` stays `Copy` and no outline search runs per frame
  (`tracking::ShownOutlines`, shared with the grab). A grab highlights its landing the same way
  (`Grab::snap_entities`: the target's and track anchors' entities, an outline's centre showing the
  whole loop, never one that moves with it), a body edge it lands on drawn as guides along the edge
  (`ViewportState::grab_preview`).

## Constraint tools

- `sketch_tools.rs` turns the selection into candidates checked by `Sketch::check_constraint`;
  `constraint_palette.rs` offers those that fit in the settings panel's card, and
  `sketch_toolbar.rs` all of them as commands and, in a window too narrow for the panel, as buttons
  disabled with what to select (`app-look.md`). Candidates are kept in `PanelState::constraint_offers` and recomputed only when the
  selection, revision, evaluation, displayed sketches or units change
  (`sketch_toolbar::ConstraintOffers`).
- Curvature (`ConstraintTool::Curvature`) takes a spline and the line, arc or spline at one of its
  ends and adds `Tangent` (left out when already there) with `Curvature`. It has no button on the
  sketch bar, whose Constrain group would grow a third row (`sketch_toolbar::OFF_RIBBON_CONSTRAINTS`),
  and is in the Constrain group's menu.
- Chaining constraints (parallel, equal, collinear, concentric, perpendicular, coincident points,
  horizontal or vertical points) relate every selected item to the first in one transaction. Coincident
  also puts every selected point on the one curve selected with them, and Tangent makes the one line
  selected (else the first item) touch each other curve. Symmetric takes the one axis selected, else
  whichever of the three items mirrors the other two best; curves are mirrored by point symmetries
  (two lines: each end with the other's end it mirrors best; two circles: centres and `Equal`; two
  arcs: ends and `Equal`, centres left to those since mirroring them too would repeat the radius), so
  no constraint repeats another.
- A candidate the sketch already has (`Relations::restating`, from `Sketch::relations` built once per
  refresh of the offers) is left out of a batch and, when nothing is left, refused as already in the
  sketch; one that contradicts a constraint (`Sketch::contradicting`) is refused naming it. A batch
  also leaves out what can never move (`SketchError::OnlyReference`: reference or projected
  geometry) and, for Fix, Horizontal, Vertical, Radius and Diameter, the texts and gears in the
  selection, refusing with the usual words only when nothing is left, so Select all and Fix locks
  the rest. These
  checks are structural, since the UI thread never solves; a geometric (not dimension) constraint added
  to a sketch that solved is then tried off the UI thread (`Action::Trial`, `constraint_trial.rs`): the
  document with the transaction applied is solved on its own thread, and the transaction applies once
  it solves, or is refused in a notice naming the constraints it conflicts with. A trial past
  `PATIENCE` (or any other failure) applies it as before, so a slow sketch is never held up; a second
  geometric constraint while one is checked waits as a queued action (`queued::Pending::ConstraintCheck`,
  `app-input.md`) and runs again from the selection once the verdict is in; `Queue::follow` carries
  it over the revision the verdict applied. The trial keeps the revision it started on
  (`Running`), and a verdict reaching a later revision is `Verdict::Outdated`: nothing applies and a
  notice says so (worded by the `Intent`: add it again, turn it on again, enter the value again),
  so an undo pressed meanwhile stands with its redo. A trial begun while one runs, a dimension value
  entered in a field, waits as a queued `Rerun::Trial`.
  Enabling a disabled constraint and editing a dimension's value are tried the same way
  (`constraint_trial::Intent`: added, turned on, changed, which words the refusal; Disable never
  conflicts and applies at once; a trial is skipped only when the evaluation of the current
  revision says the sketch fails, since the one still shown after a Resolve is older), so a stale reference dimension or a constraint the geometry has
  left is refused in words naming what it conflicts with instead of leaving the sketch `Conflicting`.
- Every notice naming the constraints a sketch conflicts on or repeats carries their ids in a
  `constraint_remedies::ConstraintRemedies` (sketch and `ConstraintId`s, never their words) and
  offers a Resolve button (`constraint_remedies::button`, `RESOLVE`): a trial's refusal
  (`Refusal::Conflict::conflicting`, the existing constraints only, a new one having no id) and a
  drag ending on a conflicting sketch (`Model::conflict_remedies`) as the status bar's
  `NoticeAction::Remedies`, a conflicting sketch's error in the tree (`FeatureError::constraints`),
  and a redundant constraint's callout in its card (itself and `Redundancy::duplicates`). Its menu
  lists each constraint still in the sketch, worded from the sketch when shown, with Select (enters
  the sketch if not edited and replaces the selection with it through `Action::Select`, the view
  left where it is), Disable while it is active (`ActivityChange`, applied at once) and Delete
  (`sketch_tools::remove_items`), each an ordinary undoable change; the status bar offers it while
  one of them is left (`Model::offers`), and an edit clears the notice as any other.
- Disable (`Command::ToggleConstraintActive`, `sketch_tools::ActivityChange`) switches the selected
  constraints off, or on when none is on. A disabled dimension is a reference: its label shows the
  measured value in parentheses in the muted `Standing::Inactive` colour.
- Dimensions start at the displayed geometry's measured value. Every sketch transaction first settles
  the sketch to the last result when up to date (`Model::settled_sketch`).
- Scale the whole sketch on its first dimension (`Command::ToggleFirstDimensionScales`, off by
  default, session-only in `ViewportState::first_dimension_scales`) makes a value typed in a
  dimension's canvas field (`sketch_tools::dimension_change`) scale every point and circle of the
  settled sketch about its origin by the new value over the measured one, in the same transaction. It
  applies only to an active length dimension that is the sketch's only active dimension, with no
  active `Fix`, no projected geometry and the sketch settled.
- A new dimension is already determined when every entity it measures is
  `EntityState::FullyConstrained` in the settled solution (`Model::settled_solution`, none while a
  recompute is pending), or else when `Sketch::determines` finds its measurement held by the other
  constraints on the settled geometry (`sketch-solver.md`), so a rectangle's width across from its
  dimensioned side is determined while the rectangle still moves. It is added inactive in the same
  transaction ("Add reference ...") with a notice, and takes no focus (`sketch_tools::Measuring`).
  The cheap answers (not a dimension, rho, every entity held still) are `Determination::Known` on
  the UI thread; `Sketch::determines` runs there too only while the settled sketch has at most
  `MEASURED_IN_PLACE_ITEMS` entities and constraints together (under a millisecond, its cost
  being linear in the sketch, `sketch-solver.md`). On a larger sketch `add_constraints` returns
  `Adding::Measuring`, and `Action::MeasureDimension` measures it on the constraint trial worker
  (`Trials::measure`, `Checked::Dimension`), cancellable, its revision kept and refused as busy
  exactly as a trial; nothing is added until the answer (`Verdict::Measured`) builds the one
  transaction from it (`Measuring::added`) with the notice, and the driving dimension's value then
  opens where the add came from (`ValueEntry`: the canvas field for Smart dimension, the panel's
  focus for a dimension button) through `Model::take_entered_dimension`, which `app::perform` hands
  on. Past `PATIENCE` a dimension still unmeasured drives, as when measuring fails; with no thread to
  start it is measured in place (`ui_tests/sketch_dimensions.rs`).
  A dimension asked for while the sketch is not settled (a recompute running, cancelled or stopped,
  so `Model::settled_sketch_result` is none) waits: `Measuring::awaits_settling` makes
  `Model::measure_dimension` queue it (`queued::Rerun::Dimension`, `Pending::SketchShown`), with the
  progress note and Esc of any queued action, or refuse it in words when nothing is recomputing. Once
  the recompute ends `Model::measure_settled_dimension` re-measures its values on the settled
  geometry (`Measuring::refreshed`) and judges it as usual, so a width changed a moment ago is
  dimensioned from the opposite side as a reference, not as a stale driving value
  (`ui_tests/sketch_removal.rs`).
- Smart dimension (`Tool::Dimension`, `dimensioning.rs`) takes the geometry clicked after it and
  what was selected when it started: the selection holds its picks, keeps only what the tool can
  pick (`dimensioning::picks`: the edited sketch's entities and body items) when it starts, and is
  cleared when it ends. A selection that already makes a dimension without a placing click adds it
  at once, as a second click would, one it refuses is let go
  (`ViewportState::dimension_selection`, run once after the tool starts). A
  click on a sketch item picks it (again lets it go); `dimensioning::fitting` chooses the dimension: a
  line's length, circle's diameter or arc's radius for one pick, the angle between two non-parallel
  lines, otherwise the distance between two picks (origin and axes included). A second pick adds its
  dimension at once, except two points (`dimensioning::awaits_placement`), which wait for a click
  placing it; a single pick waits for a second, and Enter or a click on empty space adds the single
  one. Enter always adds the aligned distance, the length or the radius. The placing click chooses
  (`dimensioning::placed`): for two points or a lone line, within their horizontal span above or below
  the horizontal distance, within their vertical span beside them the vertical one, elsewhere (and
  always for level or upright ones) the aligned one; for a lone arc, outside its sweep its radius, beyond
  it within its sweep its length, and inside it by the distance from its centre in shares of its
  radius (`dimensioning::arc_part`): from three quarters out its radius, from two fifths its diameter
  (`Constraint::Diameter`, as for a circle), nearer the centre its sweep, so a radius or diameter is
  placeable on an arc of any sweep and the prompt names the bands (`ARC_PLACING`) and what the click
  would add. A point or circle and a slanted line, or
  two circles, also wait when their horizontal and vertical offsets are both above zero
  (`dimensioning::offset_ends`, from `Sketch::axis_offset_ends`). A lone ellipse or elliptical arc adds
  its major and minor radii (`MajorRadius`, `MinorRadius`); an ellipse picked with a point or any curve
  takes the distance between them (`Sketch::ellipse_gap`), an elliptical arc and a line sharing an end
  the angle; more picks are refused in words, its centre and axis points dimensioning the rest. A lone
  conic takes its rho (`Constraint::Rho`, through the Radius candidates), never added as a reference,
  as rho is no freedom other constraints could take up (`sketch_tools::determination`). A point and a
  construction line wait for placement (`dimensioning::about_axis`): across the line the diameter
  (`Constraint::AxisDiameter`, labelled Ø), on the point's side the distance. A spline waits for a
  point, line, circle, arc or ellipse, whose distance is the dimension (from a curve, the gap where
  the spline bulges toward it, `Sketch::spline_gap`); another spline is refused. A line and an arc
  sharing an end take the angle between them there (`sketch_tools::angle_to_arc`), never waiting for
  placement (`Sketch::angle_vertex`). It goes through the same candidates, checks, reference rule and
  inline field as the dimension buttons (`ConstraintTool::candidates_among`, `add_constraints`). With
  the tool active labels are not interactive, Activate picks the highlighted item as a click would, and
  Escape lets go of the picks before leaving the tool. Body corners, round-edge centres and edges are
  picked too and projected with the dimension (Snapping).
- Constraint states, degrees of freedom and redundancies come from the last evaluation
  (`sketch_status.rs`, `scene.rs`), never from solving on the UI thread (drags solve on their own
  worker).

## Constraining automatically

- Add the relations the drawing shows (`Command::FindRelations`), Dimension fully from a datum point
  (`DimensionFromDatum`, taking the one selected point) and Check the sketch for flaws (`CheckSketch`)
  open the Constrain automatically panel (`tidy_panel.rs`, a right-hand panel sharing the side
  panels' room) at its Relations, Dimensions or Check task; a segmented control switches between
  them. They are in the Sketch menu, the palette and the sketch bar's Constrain and Dimension group
  menus, with no button there, as the Dimension group would widen the bar and wrap it into
  another row.
- `Tidying` (`tidying.rs`, in the `Workspace`) works on the settled sketch only
  (`Model::settled_sketch`; "Waiting for the sketch to solve…" otherwise) on a thread of its own, since
  finding relations and dimensions solves (`sketch.md`): a job per basis (feature, revision,
  evaluation, task, tolerance, chosen kinds, datum), the one in flight cancelled when the basis
  changes, so the panel is redone after every change, an applied proposal included, and then says
  nothing is left. It closes when sketch editing ends or another sketch is edited, and with a new
  session.
- Relations and Check take a tolerance (`Looseness`: Tight, Normal, Loose, shares of the sketch's
  extent and angles, in the document's unit), Relations a checkbox per `RelationKind`, Dimensions the
  datum (selected point or origin; if the selection is not a point, `Tidying::datum_fallback` shows
  a muted note explaining the fallback to the origin). The proposal is listed by kind with what
  adding it leaves free, a dimension with its measured value, a flaw in words with its remedy; at
  most `MAX_LISTED` rows a group. Each proposed relation and dimension carries a checkbox
  (`Tidying::excluded`) so individual suggestions can be left out before applying; its entities are
  highlighted in the view as hovered geometry is (`ViewportState::preview_entities`, under the
  pointer's own hover, skipping unchecked rows), a hovered row's alone.
- The primary action sits in a footer (Add N relations, Add N dimensions, Fix N flaws) counting only
  checked items and applies the checked proposal as one undoable transaction settled first;
  dimensions go into the document's unit (`sketch_tools::in_unit`). A flaw's own button applies its
  fix alone; a fix set drops added constraints touching removed geometry. A sketch that does not
  solve is refused in words (`TidyError::Unsolved`).

## Status pills

- `sketch_status::show` (the sketch's card in the tree) draws the status pill and, in words, a pill
  each for redundant constraints, open ends and points beyond their curves, at the top of the settings
  panel too. The sketch bar's header, drawn only in a window too narrow for that panel, keeps one height whatever the status: the title on its first line with the counts at the right end
  as `widgets::count_pill`s (an icon per kind, `icons::REDUNDANT`, `OPEN_ENDS`, `BEYOND`, and the
  number; words in the hover and accessible name; `sketch_status::counts_from_the_right`), the title
  truncating to leave room, and the status pill alone on the second line, the header at least as wide
  as the widest status (`sketch_status::widest_status`), so the bar and the view below never move as
  the status changes.
- Pills that act are `widgets::PillRole::Button`s (named "<words>: <what a click does>) and return a
  `sketch_status::StatusRequest`: a failed or conflicting status shows the problem in the card
  (`ShowProblem`), degrees-of-freedom runs Select what is still free, open ends Select the open ends
  (`Command::SelectOpenEnds`: selects their points and frames them, `ViewportState::fit_requested`)
  and redundant Select the redundant constraints (`Command::SelectRedundant`: selects each
  `Redundancy::constraint`, ready for Delete); both are sketch-scope commands refused in words without
  a solved sketch or with none (`sketch_status::StatusSelectError`).
  Other statuses and the points-beyond count stay plain. In the tree card the selecting pills act only
  for the edited sketch, through `PanelState::sketch_command`, which the app triggers before the
  viewport runs its commands.

## Open ends, beyond points and regions

- The edited sketch's open ends (`SketchResult::open_ends` of its up-to-date result) are ringed in
  `Chrome::warning` (`annotations.rs`, only those in view, one ring per `RING_MERGE` square), counted
  beside the status and in the 3D view's description, so an outline that will not close is seen while
  drawing rather than when the extrusion fails. Where more than `MOST_RINGS_PER_CELL` rings fall in
  one `RING_CLUSTER_CELL` square they become one double ring (`CLUSTER_RADIUS` round the ordinary one,
  told by shape, not colour) at their centroid (`annotations::open_end_marks`, over flat screen grids,
  `ScreenGrid`, `ScreenCells`). Its hover (`Hover::OpenEnds`) says how many ends it stands for and to
  zoom in; it senses hover only, so clicks and the scene's hover reach the geometry beneath, and open
  ends stay reachable through the keyboard highlight and Select the open ends.
- Points held past the drawn ends of their line or arc (`SketchResult::beyond`) are marked likewise in
  `Chrome::muted`: a dashed extension from the curve's nearer end to the point and a ring, counted as
  information (hover `sketch_status::BEYOND_HELP`) and in the 3D view's description, not a warning,
  since a point on a line's extension is often meant (`Target::Extension`).
- The edited sketch's closed regions (its result's display regions) are tinted `closed_region` on the
  front layer (`scene::Builder::closed_regions`), while the shown geometry is the result's
  (`same_geometry`), so a drag never shows regions it left behind. With Select active
  (`Context::selecting`) each is `Pickable::SketchRegion`, the area between crossings: hover tints it,
  a click selects it, Shift or Ctrl adds, curves and points win near them, a drag starting on one
  draws a box. Other tools leave them unpicked. Outside sketch editing, with no feature open and
  nothing chosen in the view, or while a loft chooses its profiles (`Context::picks_shown_regions`),
  every shown sketch's regions are drawn and picked likewise, like faces, on `Layer::Model` (a body in front hides them, one lying on a face
  draws over it). Extrude and Revolve take the selected regions (`app-modelling.md`), and Measure
  reads their area and section (`app.md`). A sketch too large for recompute to find them unasked gets
  them asked for each frame it is edited (`Model::request_regions`, one request per result), and
  their arrival moves the displayed sketches' generation so the cached scene picks them up.

## Displayed sketches

- `Model::displayed_sketch` (`display.rs`) is the definition with solved positions wherever the last
  result has the same entity. `DisplayedSketches`, owned by `Model` and handed to the scene through
  `Sources`, works it out once per sketch and keeps it, with the bounds of its points that fitting and
  the reference size use, until the document or evaluation changes (`forget`). Its `generation` moves
  on `forget` and when a dragged sketch is shown or dropped, which the cached scene watches (`app.md`).

## Tracing reference images

- Reference images (`app-modelling.md`) stay drawn while a sketch is edited and are never picked
  then, so drawing tools place points, snap to sketch geometry and show their previews over a
  picture as anywhere else, and the edited sketch's curves draw over it (`render.md`). Insert
  reference image… while a sketch is edited puts the picture on that sketch's plane and keeps the
  sketch open (`ui_tests/reference_images.rs`).

## Annotations

- Drawn with the egui painter (`annotations.rs`; placement in `annotation_layout.rs` over the
  unit-free part shared with drawing export, `caditor_sketch::annotation`: what each dimension
  measures, lanes, label obstacles) from the displayed geometry through the current view. Unplaced
  dimensions sit away from the sketch's centre, and linear ones measured along one line on one side
  with overlapping spans stack into lanes (`annotation::lanes`, shortest nearest, `LANE_SPACING`
  apart); other constraints are glyphs stacked beside each constrained entity on the opposite side.
  An unplaced radius or diameter of a whole circle leads out at `CIRCLE_LEADER_DIRECTION` unless
  its label, arrowhead or leader would cover another dimension's label, arrowhead or level or
  upright line: `annotations::clear_leaders`, after every dimension is laid out, tries the
  directions of `annotation_layout::turned_leaders` (quarter turns first, then eighths) and keeps
  the least covered (`DimensionLayout::drawn_footprints`), each settled leader an obstacle to the
  next. An arc's leader stays at the middle of its sweep, and drawing export keeps the one
  direction.
- A dimension too short for its arrows or value is laid out by the same rule as drawing sheets and
  sketch export (`caditor_sketch::annotation::SpanLayout`), in screen points with `ARROW_LENGTH` as
  its height, so a span under two arrows and their clearance turns the arrows in from outside each
  with a stub of line beyond, and one under the label chip's width along the line (the chip is
  never turned: its extent along the line is its width and height weighted by the line's screen
  direction) and a clearance each side sets the value beyond one arrow with the line run on under
  it. `annotation_layout::layout` takes the chip's size for it (`canvas::chip_size`). Distances
  (`Straight`, also point to line and point to circle) and an angle's or arc's arc (`Swept`) follow
  it; a radius or diameter under `arrow_fits` points its arrows in from outside. An unplaced
  value goes to the end that reads rightward on screen (upward for an upright line), a placed one
  that lies within the span to the end the label leans to, and a placed one beyond the span stays
  where it was dropped. `DimensionLayout::label` is where the value is drawn, so the label's rect
  (picking, hover, the backdrop, obstacles) and the editing field open there.
- Dragging a dimension's label places it: the offset is stored with the dimension (`sketch.md`) in its
  `LabelFrame` (relative to the geometry, so it keeps its place as the geometry moves), and the drop is
  one undoable "Move dimension label" transaction. A placed distance runs its dimension line through
  the label; a placed radius or diameter points its leader at it; a placed angle, arc length or sweep
  takes the label's distance as its arc's radius; the others draw a leader. Placed dimensions take no
  lane. From the keyboard, Move selected geometry with one dimension alone selected
  (`annotations::label_to_move`) opens "Move to" at the label (`@` for an offset).
- Labels are drawn above every mark, so nothing crosses their text: each `Annotations::show` paints
  dimension lines and arrows, collapsed dots, points beyond, open-end rings and then glyphs, and
  hands its labels (backdrop, text, high-contrast frame) to a `canvas::Labels` that the viewport
  paints once every surface, the Smart dimension preview and the feature values
  (`ModelDimensions::show`) have drawn their marks. Lines of one dimension or sketch therefore never
  cross another's label, and the geometry, snap and inference markers of the 3D view sit under all
  of egui. A label still hides what lies beneath it, so it steps aside when the pointer needs that:
  while a tool other than Select takes the pointer (`Surface::interactive` false) and marks
  something at it (any drawing tool, which always marks the point it would place, or another tool
  with something hovered), a label within `AIM_CLEARANCE` of the pointer (`Surface::aim`) is left
  unpainted until the pointer leaves, so the snap, point or open end beneath shows with its snap
  name beside the pointer. With Select the label itself is the hover target and can be dragged
  aside. `ui_tests/dimension_labels.rs` pins both.
- Glyphs keep clear of dimension labels and each other (`annotation_layout::place_glyphs` over
  `Obstacles`); when nothing is free the least covered place wins, only while covered by at most
  `MOST_GLYPH_COVER`, and a group whose unshifted places lie in cells already `FULL_CELL_SHARE`
  covered is left out without trying any (`Thinning::WhenCrowded`), so a zoomed-out dense sketch shows
  as many glyphs as fit. A thinned group anchored on a line under `COLLAPSED_BELOW` points on screen
  (`annotation_layout::collapses`) is left out unless one of its constraints conflicts or is
  redundant. A group anchored on a selected entity, or holding a selected or keyboard-highlighted
  constraint, is placed first and always (`Thinning::Never`, `ViewKey::kept` and `forced`). An
  entity's anchor is clipped to the view first (`within_view`; off-screen entities get no glyphs) and
  places are generated lazily from the middle out, at most `MAX_GLYPH_SHIFTS` each way, so zooming in
  never makes a frame walk a line's full length. An entity shows at most `MAX_STACKED` glyphs: past
  that the last slot is a "+N" mark whose hover lists the rest and whose click selects the first and
  opens a popup listing every hidden constraint (with hover highlight, click to select, disable/enable
  and delete).
  Show or hide constraint glyphs (Alt+G, `ViewportState::glyphs_shown`, shown at start unless
  Preferences › Sketching says otherwise) hides them all, dimensions staying; the keyboard
  highlight then steps through dimensions only (`step_highlight`) and drops a highlight on a glyph. Auto-hide crowded
  dimensions and glyphs (`Command::ToggleAutoHideMarks`, `ViewportState::auto_hide_marks`, on at
  start unless Preferences › Sketching turns it off; `Surface::auto_hide`, `ViewKey::auto_hide`)
  hides dimensions, constraint glyphs, open-end marks and points beyond curves independently once
  too many are in view (`AUTO_HIDE_DIMENSIONS` / `AUTO_SHOW_DIMENSIONS`, `AUTO_HIDE_GLYPHS` /
  `AUTO_SHOW_GLYPHS`, `AUTO_HIDE_OPEN_ENDS` / `AUTO_SHOW_OPEN_ENDS`, `AUTO_HIDE_BEYOND` /
  `AUTO_SHOW_BEYOND`, with hysteresis so zooming or panning at the edge does not blink): selected,
  highlighted, dragged, inline-edited and field-waiting constraints, conflicting constraints,
  non-excessive redundant constraints, and marks on up to `MAX_KEPT_ENTITIES` selected entities
  (including their defining points, so selecting a circle shows its centre's constraints and
  dimensions) stay visible, while Select All on a huge sketch stays hidden. While any kind is
  auto-hidden (`Annotations::auto_hidden`, `AutoHidden`; `ModelDimensions::auto_hidden` outside
  sketch editing), `ViewportState::show_crowded_marks_note` draws a clickable canvas button under
  the display style picker naming what is hidden and turning `auto_hide_marks` off for the session
  when clicked. Labels use `canvas::body` on the canvas backdrop, glyph letters `canvas::emphasis`.
- Labels show the expression in the document's naming, followed by its value when not a literal;
  conflicting and redundant constraints take the error and warning colours. Label texts are cached per
  sketch (`annotations::LabelTexts`), their measured sizes by text across revisions (`SizesKey`, at
  most `MAX_MEASURED_TEXTS`), and a mark's description is formatted only for its hover
  (`annotations::Hover`), so a still frame formats and evaluates nothing.
- Marks are worked out in two cached stages: `annotations::Measures` (what each dimension measures,
  lane, label frame, `annotation_layout::Reach`, glyph groups, open ends, points beyond; keyed by
  `SketchKey`: feature, revision, evaluation, displayed sketches, dragged label) and
  `annotations::Marks` (laid-out dimensions, placed glyphs, projected ends; also keyed by the
  `SketchScreen`, view rectangle, units, dragged offset, edited and forced dimensions and Show glyphs:
  `ViewKey`), so a still frame only paints and interacts. Layout projects through
  `SketchScreen::projector` (`caditor_render::PlaneProjection`). Only a dimension whose reach is near
  the view is laid out (`Reach::on_screen`, `ScreenReach::near_view`, within `DIMENSION_OFFSET`,
  `ANGLE_RADIUS` and `LABEL_REACH`), so obstacle avoidance sees every label that can reach a shown
  glyph; selected, highlighted, dragged, inline-edited and field-waiting dimensions are laid out first
  and wherever they are, so Move to and `Focus::Dimension` reach an off-screen label. Any other whose
  reach spans under `COLLAPSED_BELOW` points (`ScreenReach::collapses`; never a zero-length one) and
  neither conflicts nor is redundant becomes a collapsed mark (a `COLLAPSED_RADIUS` dot per
  `COLLAPSED_SPACING` cell, hoverable, clickable to select and lay out, double-clickable to edit); one
  in cells already `FULL_CELL_SHARE` covered is dropped (`annotation_layout::crowded`), and a laid-out
  label covered by more than `MOST_LABEL_COVER` is dropped with its dimension
  (`annotation_layout::mostly_covered`). Drawing export (`caditor-file`'s `export/annotation.rs`)
  places every dimension and shares none of this thinning. The ignored
  `frame_costs_on_a_large_sketch_and_a_large_model` (`viewport.rs`) and
  `sketch_card_costs_on_a_large_sketch` (`feature_tree.rs`) time it on `large_sketch`.
- Labels and glyphs are `Pickable::SketchConstraint`: hover highlights the entities, click selects
  (Shift or Ctrl toggles), right-click selects and opens the sketch context menu (which offers
  Disable/Enable or Make reference/driving when constraints or dimensions are selected, as the
  feature tree's constraint rows do too), Delete removes selected constraints and entities in one
  transaction. They are painted but not interactive while a drawing tool is active. While Smart
  dimension is active, `Annotations::paint_preview` draws a live ghost preview of the candidate
  dimension (including circles' inside-Radius vs outside-Diameter placement and arc radial bands),
  and clicking to place persists the pointer's `LabelFrame` offset in the same transaction. Only marks within `POINTER_REACH` of
  the pointer, the dragged label and a mark holding focus are handed to egui each frame
  (`PointerReach`); egui hit-tests against the previous frame's widgets, so the reach is wide enough
  that a mark is registered before the press that lands on it. Keyboard users reach marks through the
  highlight commands, never Tab.
- Double-clicking a label opens an inline `commit_field` with the value selected, as does a new
  dimension or any `Focus::Dimension` of the edited sketch, which the app takes from the panels and
  hands to the viewport, waiting until the dimension can be drawn (`Annotations::request_field`, as
  for a double-click on a collapsed mark, which is not laid out until requested).

## Dimensions on the model

- Show or hide dimensions on the model (`Command::ToggleDimensions`) is a session-only view toggle
  (`ViewportState::dimensions_shown`, off at first unless Preferences › Sketching turns it on). While on and no sketch is edited,
  `ViewportState::annotate` hands `model_dimensions::ModelDimensions` the view and the subjects: the
  feature of the highlighted or hovered item (`viewport::feature_of`), the rows chosen or hovered in
  the tree, then the features of the first `SUBJECT_ITEMS_READ` selected items, at most `MAX_SUBJECTS`
  and never the open feature, whose handles already show its values. The feature of an open field and
  of a hovered value label stay subjects (`ModelDimensions::held`), as does the sketch of an open
  sketch-dimension field, so a hidden sketch shown through hover is not dropped with the field.
- Sketch dimensions: every active sketch that is not hidden, plus the sketch a subject sweeps
  (`feature_values::sketch_of`) or a subject sketch itself even when hidden; a sketch several features
  sweep shows once. Each has its own `Annotations` laid out on its solved plane with
  `Surface::outside`: the same cached `Measures` and `Marks`, lanes, thinning and collapsing as the
  edited sketch, but no glyphs, open ends or points beyond, labels that do not drag or select, and an
  inline field opened by double-click or Enter.
- Labels are thinned across all sketches and features through one obstacle grid a frame: feature
  values are placed first (those of the first subject with values always, any other left out when
  labels placed before it cover it by more than `MOST_LABEL_COVER`), and their rectangles seed each
  sketch's layout in turn (`Surface::taken`, part of `ViewKey`), each sketch's labels joining the grid
  for the next (`Annotations::label_rects`), so labels of two sketches never overlap.
- Feature values (`feature_values.rs`) cover extrusion distances (`ValueSlot::Extrude`), revolve
  angles, fillet radius and chamfer distances, shell thickness, hole diameter and depth, offset face
  distance, primitive sizes (`ValueSlot::Primitive`), non-zero move offsets (`ValueSlot::MoveOffset`),
  thread depth, and pattern counts, spacings and angle, each with the panel row's caption, dimension
  and `feature_fields::Rule`, worked out when the revision, evaluation, units or subjects change. Each
  is drawn as a `value_shapes::Drawn`: dimension lines along the reach (`reach_handles::reach_lines`),
  arcs about the axis (`turn_handles::turn_arcs`), paths with end ticks for hole and offset face, a
  leader with a dot on the largest face the feature made for fillet, chamfer and shell, else a stack
  under the centre of the faces the feature made (`FaceOrigin`, `origin_feature`) or of its body.
  Labels read `<caption> <value>` or `<caption> <expression> = <value>` in `canvas::body` on the canvas
  backdrop, announced as buttons "<feature> <caption>: <text>".
- A label whose value is a parameter, owned (`ParameterOwner::Feature` with the caption, or a
  dimension's) or a bare reference to a model parameter, reads `name = value`
  (`field::driving_parameter`), and its field holds `name = expression` (`field::driven_text`): typing
  `name = expression` renames that parameter and sets its expression (`NamedField::through_reference`,
  refused in words for a measured parameter), typing a value alone replaces the reference. Otherwise
  the field follows the feature panel exactly (`NamedField::transaction`, `feature_values::change` a
  checked "Edit <feature>" `SetFeatureKind`; for a sketch dimension `field::dimension_edit` with
  `Reference::Followed`), each commit one undoable transaction.
- Keyboard: the shown labels (laid out or collapsed sketch dimensions as `Pickable::SketchConstraint`,
  feature values as `Pickable::FeatureValue`, which nothing selects or picks) follow the scene's
  pickables in the highlight order, stay highlighted while shown (`ModelDimensions::holds`), and Enter
  or Activate opens the highlighted one's field (`ModelDimensions::open`).
