---
paths:
  - "crates/caditor/src/properties_panel.rs"
  - "crates/caditor/src/solid_tools.rs"
  - "crates/caditor/src/body_reach.rs"
  - "crates/caditor/src/extrusion_detection.rs"
  - "crates/caditor/src/solid_panel.rs"
  - "crates/caditor/src/sweep_tools.rs"
  - "crates/caditor/src/pipe_tools.rs"
  - "crates/caditor/src/pipe_panel.rs"
  - "crates/caditor/src/loft_tools.rs"
  - "crates/caditor/src/loft_panel.rs"
  - "crates/caditor/src/coil_tools.rs"
  - "crates/caditor/src/coil_panel.rs"
  - "crates/caditor/src/helix_tools.rs"
  - "crates/caditor/src/helix_panel.rs"
  - "crates/caditor/src/rib_tools.rs"
  - "crates/caditor/src/rib_panel.rs"
  - "crates/caditor/src/blend_tools.rs"
  - "crates/caditor/src/blend_panel.rs"
  - "crates/caditor/src/shell_tools.rs"
  - "crates/caditor/src/shell_panel.rs"
  - "crates/caditor/src/offset_face_tools.rs"
  - "crates/caditor/src/offset_face_panel.rs"
  - "crates/caditor/src/delete_face_tools.rs"
  - "crates/caditor/src/delete_face_panel.rs"
  - "crates/caditor/src/emboss_tools.rs"
  - "crates/caditor/src/emboss_panel.rs"
  - "crates/caditor/src/move_face_tools.rs"
  - "crates/caditor/src/move_face_panel.rs"
  - "crates/caditor/src/draft_tools.rs"
  - "crates/caditor/src/draft_panel.rs"
  - "crates/caditor/src/replace_face_tools.rs"
  - "crates/caditor/src/replace_face_panel.rs"
  - "crates/caditor/src/split_face_tools.rs"
  - "crates/caditor/src/split_face_panel.rs"
  - "crates/caditor/src/primitive_tools.rs"
  - "crates/caditor/src/primitive_panel.rs"
  - "crates/caditor/src/combine_tools.rs"
  - "crates/caditor/src/combine_panel.rs"
  - "crates/caditor/src/move_tools.rs"
  - "crates/caditor/src/hole_tools.rs"
  - "crates/caditor/src/hole_panel.rs"
  - "crates/caditor/src/hole_placement.rs"
  - "crates/caditor/src/thread_tools.rs"
  - "crates/caditor/src/thread_panel.rs"
  - "crates/caditor/src/first_pick.rs"
  - "crates/caditor/src/move_panel.rs"
  - "crates/caditor/src/move_manipulator.rs"
  - "crates/caditor/src/manipulator.rs"
  - "crates/caditor/src/reach_handles.rs"
  - "crates/caditor/src/mirror_tools.rs"
  - "crates/caditor/src/mirror_panel.rs"
  - "crates/caditor/src/scale_tools.rs"
  - "crates/caditor/src/scale_panel.rs"
  - "crates/caditor/src/scale_model.rs"
  - "crates/caditor/src/configurations.rs"
  - "crates/caditor/src/datum_tools.rs"
  - "crates/caditor/src/datum_panel.rs"
  - "crates/caditor/src/pattern_tools.rs"
  - "crates/caditor/src/pattern_panel.rs"
  - "crates/caditor/src/sketch_pattern_tools.rs"
  - "crates/caditor/src/feature_fields.rs"
  - "crates/caditor/src/reference_picking.rs"
  - "crates/caditor/src/visibility.rs"
  - "crates/caditor/src/sketch_placement.rs"
  - "crates/caditor/src/new_sketch_panel.rs"
  - "crates/caditor/src/plane_selector.rs"
  - "crates/caditor/src/reference_rows.rs"
  - "crates/caditor/src/leaving_out.rs"
  - "crates/caditor/src/principal_tree.rs"
  - "crates/caditor/src/feature_tree.rs"
  - "crates/caditor/src/reversing.rs"
  - "crates/caditor/src/flip_verdicts.rs"
  - "crates/caditor/src/body_selection.rs"
  - "crates/caditor/src/handle_snap.rs"
  - "crates/caditor/src/hole_handles.rs"
  - "crates/caditor/src/hole_on_curve.rs"
  - "crates/caditor/src/hole_placement/**"
  - "crates/caditor/src/last_values.rs"
  - "crates/caditor/src/mate_panel.rs"
  - "crates/caditor/src/mate_tools.rs"
  - "crates/caditor/src/place_handles.rs"
  - "crates/caditor/src/removal.rs"
  - "crates/caditor/src/split_panel.rs"
  - "crates/caditor/src/split_tools.rs"
  - "crates/caditor/src/turn_handles.rs"
  - "crates/caditor/src/curve_track.rs"
  - "crates/caditor/src/value_gauges.rs"
  - "crates/caditor/src/value_handles.rs"
  - "crates/caditor/src/projecting.rs"
  - "crates/caditor/src/similar.rs"
  - "crates/caditor/src/image_tools.rs"
  - "crates/caditor/src/image_panel.rs"
  - "crates/caditor/src/image_textures.rs"
  - "crates/caditor/src/image_handles.rs"
---

# Modelling tools in the app

Tools without a ribbon button (it stays one row) live in the Model menu, the ribbon group menus and
the palette: Offset face, Delete face, Emboss, Move face, Draft, Replace face, Split face, the
primitives, Pipe, Loft, Coil, Rib, Thread, Copy body, Split body, Mate body, Mirror faces, Curve and
Point pattern, Coordinate system, Helix, Flat spiral, Scale model and Configurations. Sweep has a
button in the Solid group and a Model menu row. The 3D view's right-click menu offers the matching
tools for selected sketch curves (`view_menu::SKETCH_TOOLS`: Extrude, Revolve, Sweep, Pipe, Loft,
Rib, Hole, Emboss, Split face, Curve pattern, Point pattern), edges (`view_menu::EDGE_TOOLS`:
Fillet, Chamfer, Sweep, Pipe, Curve pattern), and faces (`view_menu::FACE_TOOLS`: Extrude, Revolve,
Loft, Hole, Fillet, Chamfer, Offset face, Delete face, Emboss, Move face, Draft, Replace face,
Shell, Split face, Thread, Mirror faces, Datum plane). Panel rows, keys and wordings are in the
`*_panel.rs` files; this file holds the behaviour behind them.

## Preview while open

- A feature that makes or changes a body, while open, draws that body see-through at `PREVIEW_ALPHA`
  (`scene::previewed_bodies`), faces still picked; solid when closed or while choosing in the view. A
  feature choosing nothing on the state before it (move, combine) draws its result solid and the body
  before it at `GHOST_ALPHA`, never picked (`scene::OpenView::Ghost`).
- An open fillet or chamfer that computed (`FeatureState::UpToDate`) draws its result with unpicked
  faces and edges, and over it the edges of the body before it, still `Pickable::BlendEdge`
  (`OpenView::Result`, `Builder::open_result`); hidden ones stay hidden since unpicked faces write
  depth in the pick pass. An open shell that computed draws its hollow result likewise, faces carried
  from the body before as `Pickable::ShellFace`, opened ones in the selected colour, and over the
  opening the opened faces of the body before, see-through and still picked (`Builder::opened_faces`),
  so a click on the opening closes it. A failed or pending blend or shell shows the body before it
  (`OpenView::Before`).
- Material-removing features (extrusion or revolve removing, hole, modelled thread, pattern and
  mirror of cuts) show the body solid as cut and only their tools (`Evaluation::cuts`) in
  `ScenePalette::cut_preview` over everything (`Scene::overlay_meshes`, edges on the front layer),
  never picked. Each tool is shown clipped to the body it cuts as the feature sees it
  (`bodies::clipping_body`, `shown_cut`), so a drill or thread groove hanging past the body shows
  only what it removes; the worker clips it (`Recomputer::mesh_within`) and nothing shows until
  then. A feature cutting several bodies (`Feature::bodies`) shows its tools whole, and a tool the
  kernel cannot clip shows whole too.
- Typing in any open feature's value field previews before Enter: every value row is
  `feature_fields::expression_row_drafting`; valid text becomes `Action::Preview` with the transaction
  it would commit, never applied. `Model` applies it to a copy of the document (`DraftPreview`, dropped
  when the feature closes, Escape or the field is left unchanged, and kept while the text turns
  invalid, as at `5+`, so the view never blinks to the committed body, the field showing its error;
  replaced
  whenever the feature's kind or the transaction differs). The copy keeps its parameter values
  (`Model::shown_parameters`), so a value named while typed (`h = 30`) moves arrows and a move's
  preview too.
  - The copy is computed as a draft (`document-recompute.md`); the draft's state of every body it
    changes (`Model::draft_bodies`: the feature's own body, `Feature::body`, and each body whose
    draft result is not the shown one's `Arc`, so each piece of a feature making a body of each
    piece, a split's other part and the other bodies a cut reaches) is drawn in that body's place
    once meshed (`BodyMeshes::drafted`, `OpenDraft::results`). A body only the draft has (a new
    piece) waits for Enter, since the scene draws the shown bodies. A draft replacing one of the
    same feature and revision keeps the evaluation it replaces until its own arrives
    (`Model::preview`), so a drag never falls back to the committed body between steps. A removal's
    tools are the draft's (`Model::draft_cuts`). Its face looks (colours, opacities, finishes) are
    read from the draft's evaluation too, so a face only the draft makes, such as a second piece of
    a split face, takes the colour of the face it came from.
  - A feature making no body (open datum `scene::drafted`, open thread `placed_threads`) is drawn from
    `Model::draft_evaluation_of`, handed to the scene as `Sources::draft` with `Revisions::draft` and
    `Model::draft_generation` in its key.
  - A move is not recomputed: `Model::draft_placement` places the drawn bodies
    (`MeshInstance::placement`, edges and vertices moved on the CPU). It is a `MovedBodies`: the
    placement from the committed move to the draft and, per moved body, the result it was shown
    from when the draft began (`ShownMove`), and the scene places only a body whose mesh is still
    made from that result (`MovedBodies::placement_of`), since meshes after the first arrive up to
    `SHOWN_TOGETHER_FOR` later and a body already showing its new mesh would otherwise move twice.
    The manipulator stands from the drafted move itself (`Model::draft_move`).
  - Entering the value commits, and the draft stays shown (held) until the model has recomputed and
    meshed; the field reporting it was left after the commit does not drop a held draft whose kind
    the document now has (`Model::is_committed`). A draft whose feature fails shows the body before
    it (a datum or thread its committed result), and the focused row shows the failure as an error
    callout (`feature_fields::draft_failure_row`, `Model::draft_failure`).

## What a command acts on

- A command takes the selection's target or refuses in words; it never swaps in a body, plane, sketch
  or axis the selection does not name. `Selection` keeps pick order beside its sorted set
  (`Selection::in_pick_order`; a bulk pick enters sorted).
- A body is named by selected faces, edges or vertices (`body_selection::bodies_in`) or by rows chosen
  in the tree (`body_selection::tree_bodies`: a body row, or a feature row's body;
  `body_selection::tree_or_standing` falls back to the lone shown standing body). The later of the
  two wins, since choosing in the view clears the tree's (`move_tools::chosen_body`). Move, Copy,
  Mirror, Split, Scale, Pattern, Combine (two or more tree bodies), Shell, Offset face, Delete face,
  Move face, Draft, Replace face, Split face, Remove body, Rename body and Body colour take it so;
  Extrude, Revolve, Sweep, Loft, Pipe, Hole and Emboss also take active sketches or helices chosen
  in the tree (`Offers::tree_rows`); Measure and Interference take every chosen row's body. Offers
  carry the tree's bodies and rows in their basis.
- Several candidates for one slot (two planes, two axes, curves of two sketches, faces of two
  bodies) are refused naming the conflict (`datum_tools::only_plane`, `only_axis`, `chosen_plane`,
  answering `OneChoiceError`; the datum tools' `*_from_selection` answer `DatumFromSelectionError`,
  the selection commands `SelectionRefusal`), except where pick order decides: a revolve turns about
  the line or axis picked last (`solid_tools::with_model_axis`), and a pattern's direction ignores
  edges and faces of the patterned body when an axis outside it is selected.
- What a command drops from a mixed selection is said in a notice (`body_selection::left_out_words`;
  the body card: `body_appearance::other_faces_note`).
- The tree's selection-taking commands (Place sketch, Use selected axis, Up to selected, Start at
  selected, Mirror across selected, Split along selected, datum and pattern Use selected) act on the
  open feature, else the tree's row (`feature_tree::feature_commands`); the rest act on
  `feature_tree::current_feature`.

## Where new features go

- Every tool creates its feature through `TransactionBuilder::add_feature`, so with the rollback bar
  above the end new features land right above it (`document.md`). Defaults come from the model as of
  the bar: last sketch and body are the last active ones (`Document::active_features`); faces, edges
  and datums are captured where the bar stands (`Document::bar_index`).
- A suppressed or rolled-back feature cannot be opened or edited: `SketchEditing` refuses it,
  `SketchEditing::sync` closes an edited sketch or open feature that becomes one, and the tree's Edit
  says why.
- Starting values are the `DEFAULT_*` constants of each `*_tools.rs`, except those the user has set
  before: `last_values::Remembered` names the slots (fillet and chamfer size, chamfer form and
  second distance or angle, shell thickness, hole diameter and blind depth, extrusion distance,
  linear and circular pattern counts, a linear pattern's first spacing between copies, a one-sided
  revolve's angle, a thin wall's thickness, a pipe's size and bend radius, a rib's thickness, an
  offset face's distance, a draft's angle, a moved face's distance, an emboss's depth, a circular
  pattern's total angle). `app::perform` hands every applied transaction to `last_values::changes`,
  which keeps slots a `SetFeatureKind` changed (a tool's insert changes nothing, so open-and-cancel
  never overwrites, and a spacing worked out from the body stays the start until the user edits
  one), and `PreferencesCommand::RememberLast` stores their text with the document's parameter names
  then (a feature's own named parameter stores its expression). A revolve remembers its
  turn apart from its angle, in the form slot `RevolveTurn` (`FORM_FULL_TURN` or
  `FORM_PARTIAL_TURN`), so a parameter named `full` is never read as a full turn; a full turn hides
  the older angle and the next starts full again (`solid_tools::starting_turn`), and an old stored
  `modelling.last.revolve_angle` of `full` loads as a full turn (`LastValues::from_settings`). The creators
  (`blend_tools::create`, `shell_tools::create`, `solid_tools::create` and `create_on_faces`, `solid_tools::default_wall` for the Fill switch too,
  `hole_tools::new_hole`, `pattern_tools::kind_for` and `direction`, `pipe_tools::create`,
  `rib_tools::create`, `offset_face_tools::create`, `draft_tools::create`,
  `move_face_tools::create`) take a `last_values::Starts` from `Model::last_values` against the
  current document (`Starts::of`): a text that no longer parses, evaluates, has the slot's dimension
  or the slot's sign (above zero; zero or more for a bend; not zero for an offset or moved face's
  distance, which keeps its sign) gives way to the default for that slot alone. Twist, end scale and
  loft weights are not remembered: their defaults are the common case.

## Cancelling an open feature

- Escape, Enter and the checkmark keep an open feature's changes and close it. Cancel
  (`Command::CancelFeature`, no default key; palette, Model › Features, the open row's cross, its row
  menu) closes it and takes back what was done since it opened, through `EditingCommand::CancelSolid`.
- Opening records `editing::Opened`: the feature, the `UndoMark` from when the batch of actions that
  opened it began (`app::perform` hands it to `SketchEditing::perform_after`, so a tool's `Apply`
  before `OpenSolid`, and a Choose in the view adding selected edges, count as the opening), and
  whether a step of that batch inserted the feature (`added`: Cancel removes it, worded "Cancel the new
  <name>"). Opening the already open feature keeps the record.
- `SketchEditing::cancelling` checks before undoing: `Model::undo_steps_since` the mark must still
  lead back to it (`Editor::undo_steps_since`, `document.md`), else `CancelRefusal::UndoneBeyond`
  when Undo went below the mark (Redo back to it cancels) or `HistoryChanged` when the history
  dropped it; every step since must touch only the feature and parameters it owns
  (`Transaction::touched`; the adding step excepted), else `ChangedElsewhere` naming the step. A
  refusal is a notice leaving feature and model as they are. Otherwise it performs that many
  ordinary journaled `Action::Undo`s (Redo brings them back) and closes; with nothing changed it
  only closes.
- Opening a feature while a sketch is edited, or entering a sketch or starting a new one while a
  feature is open, closes it with a notice and, when the opening batch changed the document, an
  Undo that returns to it (`app-sketching.md`, Editing context). Escape on an open feature still
  keeps its changes and closes it.
- A tool whose body has no shape yet while a recompute runs (Move, Mirror, Combine, Fillet, Chamfer,
  Shell, Offset faces, Delete face, Emboss, Move face, Draft, Replace face, Split face, Thread,
  Sweep, and Hole on a face, whose `hole_tools::create_actions` needs the body's state at the bar)
  is queued, not refused (`app-input.md`, Queued actions), and runs when the shape arrives.

## Feature panels

- Every panel runs in one order: its shape switch (Extent, Shape) or, for a shell or datum, a muted
  description (a panel with both, a hole, puts the description first); then references, values and
  options; then Body. Small exclusive choices are `segmented`; longer lists stay combo boxes. A hole
  runs Shape, Sketch, Placed on before its sizes (a slot's Length and Angle with the values), and a
  move's and a mirror's Result come before Body.
- Every value row (`feature_fields::Quantity` carries the feature) and sketch dimension is a
  `field::NamedField`: typing `name = expression` names the value (`document.md`, Model parameters).
  A new name is one transaction inserting a parameter owned by the field (`ParameterOwner::Feature`
  with the row's caption, or `Dimension`) holding what was typed (a plain number taking the field's
  unit), with the field set to it: the panel's change is built with a marker (the value negated
  twice) and `Transaction::substituting` puts the reference where the marker went, so no panel knows
  about naming; a change that drops the marker refuses as `NamedEditError::NotNameable`. A field
  holding its own named value shows `name = expression` and previews that expression; `name = …`
  typed there renames or edits the parameter (one "Edit <name>" change), a plain expression unnames
  it (`Document::releasing`).
- A mode switch keeps named values with their fields: every parameterized feature tool
  (`solid_tools`, `blend_tools`, `hole_tools`, `primitive_tools`, `pipe_tools`, `coil_tools`,
  `helix_tools`, `pattern_tools`, `draft_tools`, `shell_tools`, `loft_tools`, `move_tools`,
  `datum_tools`, `thread_tools`) passes edits through `Document::carrying_owners` with the new
  kind's captioned fields so named parameters follow renames and drop cleanly when a field goes away.
  A switch copying a value into a second field (Two sides, Two distances, Own thickness, Own angle)
  copies it unnamed (`field::copied_value`), so only one field holds the name.
- `feature_fields.rs` holds the shared rows and `Rule` wordings; panels use them rather than their own
  spacing or text. An unset reference reads None chosen; a missing body or sketch reads Missing with
  the warning colour and icon; a refused change leaves the notice "<feature name> was not changed:
  <reason>".
- A reference row offers Use selected when the selection gives a change, else Choose in the view,
  which opens the feature and starts choosing that slot (`reference_picking::Picking`, held by
  `SketchEditing` and published to panels through egui temp data each frame, since the tree's call
  signatures carry no editing state). While choosing, a click (or the activated keyboard highlight)
  is tried as the selection for that slot: it applies and stops, or leaves a warning notice with the
  reason. A datum axis keeps a first plane pending until a second crosses it. Escape stops choosing
  before anything else; opening another feature, closing this one, or choosing a value from a panel
  dropdown or quick button that satisfies the active slot (`feature_fields::stop_picking_if_for`;
  the solid's Result dropdown stops both the body and Also cuts slots, since a new body has neither
  row) stops it too; pressing Enter while a multi-pick (`Slot::keeps_choosing`) slot is active stops
  choosing and closes the open feature keeping its changes. While a slot is being chosen its row
  shows the prompt and Stop choosing (`feature_fields::choosing_prompt`, shared by every reference
  row, the shell's Own thickness and the hole's anchors and Add another hole). Lists of regions,
  blend edges and shell, offset, delete and split faces use `feature_fields::list_in_view`: Choose
  in the view (`widgets::choose_in_view`, the shared `CHOOSE_IN_VIEW` wording) opens the feature so
  clicks toggle entries, and while it is open the row shows the prompt and Stop choosing, which
  closes the feature keeping its changes, as Escape does.
- A slot that goes on choosing after a click (`Slot::keeps_choosing`: the sweep's path, a pattern's
  edges, the mirror's and move's bodies, Also cuts, loft profiles, the shell's own thickness faces,
  the draft's own angle faces, Add another hole) and every list row while open show an info pill
  `KEEPS_CHOOSING` ("Keeps choosing until Esc") beside Stop; a single-click slot has none.
- Axis references are one row, `feature_fields::axis_row` (Revolve, Pattern, Mate, Move): a combo of
  what the feature can use, with the picker under it, reading None chosen when unset.
  `model_axis_choices` lists the principal, datum and coordinate system axes above the feature
  (`pattern_tools::listed_axes`) plus the current one; a revolve adds its sketch's axes and lines and
  offers a model axis off the sketch plane disabled with the reason (`caditor_document::along_plane`);
  a mate lists them only for the axis it mates onto (`mate_tools::target_axis_change`), the moving
  axis being one of its body's, picked only.
- Plane references are one row, `plane_selector::row` (Extrude and Revolve's Up to and Starts at, a
  hole's Up to, Datum plane's Starts from, a coordinate system's XY plane, a primitive's Placed on, a
  mate's Onto or Rests on a plane, Mirror's Mirror across): a combo of every plane the feature can
  use (`datum_tools::listed_planes`: principal planes, then datum planes, then coordinate system
  planes made before it and not suppressed) with the picker under it, so a plane is chosen from the
  list, selected or clicked. The combo shows the current plane, a face included although a face is
  never listed (faces are chosen in the view), and reads Choose a plane while a slot is being chosen
  with nothing set. Choosing from the list is the same one change Use selected makes (a panel passes
  `plane_selector::row` a closure building its `Transaction`, so every refusal is the panel's own)
  and stops choosing the slot. `plane_selector::combo` is the bare list, shared with the New sketch
  card and the section view.
- A feature waiting for an input (`FeatureState::Waiting`, `document-recompute.md`) is no failure:
  its tree row shows `icons::AWAITING_INPUT` in the info tone with `MissingInput::waiting_words` as
  hint, and an info callout with the words, `MissingInput::prompt` and, while closed, Choose in the
  view starting the slot (`Slot::PatternDirection`, `Slot::SweepPath`) or opening the feature for a
  list (`feature_tree::waiting`). State words take "waiting" for the filter.

## Extrude and Revolve

- Extrude with flat faces of one body in one plane selected (no sketch edited, no sketch geometry
  selected) extrudes them: one transaction creates a hidden sketch on the first face picked holding all
  their boundary edges projected, each shared edge once (`projecting::face_projections`), and an
  extrusion of it added to that body outward, with a notice naming the sketch
  (`solid_tools::create_on_faces`). Revolve does the same with the axis, straight edge or round face
  picked last (`FaceProfile::axis`), a full turn as `RevolveAxis::Model`, refusing faces without one
  (`FaceSweepError::NoAxis`). A curved face, faces of two bodies or two planes are refused
  (`solid_tools::faces_to_sweep`, via `Offers::extrude_faces` and `revolve_faces`); a cone within
  `NEARLY_FLAT_DEGREES` of flat (a revolved sketch line a little off square to its axis) is
  refused as `FaceSweepError::NearlyFlat`, naming the face, its slope and the Horizontal or
  Vertical constraint that makes it flat. A selected face
  never falls through to the last sketch.
- Extrude run as a command (its key, the palette or a menu, not a click on its button) selects the new
  extrusion's Distance field (`field::ask_focus` with `solid_panel::field_id`, asked from
  `toolbar::solid_buttons` for the feature `solid_tools::opened_solid` finds among the actions), so
  a typed value replaces the default at once; an extrusion with no Distance field (Through all, Up
  to face, Symmetric) takes no focus, and the request lapses after `ASKED_FOCUS_PASSES`. While a
  sketch is edited the sketch bar's Extrude and Revolve buttons run the command, so they focus it too:
  the first Enter enters the distance, the next closes the feature.
- An open feature's settings are in the panel at the right of the view, or under its row in the tree
  in a window too narrow for it (`properties_panel.rs`, `app-look.md`, Settings panel).
- Otherwise they take the edited sketch, else the selection's sketch (curves of two sketches refused,
  `SEVERAL_SKETCHES`); only with nothing selected (for Revolve, nothing but the axis) do they guess the
  open extrusion's sketch, else the last shown sketch, and only while it has an even-depth region no
  feature sweeps (`solid_tools::has_unswept_regions`; a Hole guesses a sketch no hole drills,
  `Guess::Drill`). A guessed sketch some of whose regions are swept chooses only the regions left
  (`solid_tools::regions_left`), so parts of one sketch extrude as separate features. A selection
  holding no sketch is refused (`NOTHING_TO_EXTRUDE`, `NOTHING_TO_REVOLVE`). The revolve axis is the
  line, sketch axis, principal axis, datum axis, straight edge or round face picked last; the panel's
  axis picker refuses several.
- A new extrusion's operation, direction and end are detected together
  (`extrusion_detection::extrusion`, from `solid_tools::create`), a revolve's operation alone
  (`solid_tools::default_operation`, `body_reach::reached_body`). An extrusion adds to the body
  whose faces are selected with its sketch (`SweepSource::body`); one of a sketch on a face of a
  body still standing instead cuts that body, reversed into it, unless faces of another body are
  selected. Otherwise it adds to the body it reaches, else makes a new body. The body a sketch
  stands on is `solid_tools::standing_body` (`FaceBody`): its face's body when shown; when that body
  is hidden, the last shown body standing with a flat face in the sketch's plane holding one of the
  chosen regions' anchors (or, taking all regions, a curve's first point; at most
  `SAMPLES_UNDER_SKETCH`), `InPlaceOfHidden`, which the extrusion treats as the face's body; else
  `Hidden`, and nothing is cut by default. A hidden body is never the default target: the user could
  not see the cut, and `body_reach::reaches` looks only at shown bodies, so cutting it could only
  ever end in "Could not tell". Both cases say so in `Detected::told` (naming the hidden body and,
  in place of it, the shown one, pointing at Body). Three signals refine that, each deciding only
  from what the kernel judged and leaving the plain default when it could not (an unmeshed body, an
  unsupported sweep, a failed or timed-out check, `Verdict::Unknown`):
  - Direction: with the forward sweep reaching no body (or not the selected one) and the reversed
    sweep reaching one, the extrusion turns toward it (`reversed`) and adds to it, and a notice says
    so. A forward sweep touching or overlapping a body is never turned, unless it touches only along
    an edge, which cannot be added (`Reaches::meeting` answering `Meeting::OnlyAlongAnEdge`: the
    kernel's union of the sweep and the body it touches is `NonManifold`, as with a ring drawn round
    the top of a boss; run only for the body about to be added to, under a `REACH_BUDGET` of its
    own, and taken as joining when it runs out): the reversed sweep is tried as above and the notice
    says the other way meets it only along an edge, else the extrusion makes a new body and says
    why.
  - A cut that would remove nothing: when the sweep into the face's body is judged to miss it
    (`Verdict::Misses`: apart, or only touching), as with a profile drawn off the face, the
    extrusion does not cut; it takes the outward direction and a notice says the sketch lies off the
    body.
  - A profile spanning the whole face: when a thin slab of the profile under the sketch plane
    reaches the same in-plane extent of the body as a rectangle round the body's whole footprint
    does (`Reached::spans_footprint`, `Swept::spans_footprint`, asked only for the face's body),
    as with a polygon larger than the pipe it lies on, the extrusion does not cut: cutting would
    slice the body across or remove all of it. It adds outward and a notice says the sketch spans
    the face. The comparison is of boxes, so a profile covering most of the face but not its
    extremes still cuts.
  - A cut that clears the body: when the body's box ends before the distance does
    (`Reaches::clears`, measured along the sweep from the sketch plane with `BOX_SLACK`), the end is
    Through all instead of a distance, since the cut passes the body however thick it is made.
    A distance that only just reaches the far side keeps being a distance.
  - Every choice that is not the plain default says so in `Detected::told` (an info notice, an MCP
    `note`), always pointing at the panel row that changes it: an extrusion adding to a body it
    meets without faces of that body selected ("meets Extrude 1, so it is added to it", left out
    where another sentence already told it adds), a cut that clears the body ("ends at Through
    all", End), a cut or an addition whose check ran out of `REACH_BUDGET` or could not be made
    ("Could not tell where the sketch reaches…", or the addition's "no time to check whether it
    meets it only along an edge", `Meeting::Unchecked`), Result. An ordinary cut into the face's
    body or a new body of an unreached sketch is the default and says nothing.
  - Reaching is decided once, at creation, on the UI thread from the evaluation shown (one
    `REACH_BUDGET` for all the sweeps one extrusion tries, `body_reach::reaches` taking the
    deadline): only shown bodies standing at the bar (`Document::bodies_standing`, so never one a
    Combine consumed) whose `SolidResult::bounding_box` meets a bound of the sweep (outline widened
    by a wall's thickness and a slack, swept by the distance or turned about the axis) are looked
    at, so with nothing near no kernel work is done. For those the tool is swept as the feature will
    be and checked with `caditor_kernel::interference` under a `REACH_BUDGET` deadline through the
    kernel interrupt. An overlap ranks above a touch, several overlaps go to the largest volume,
    ties (within `SAME_VOLUME`) and touches to the later body in the tree; a check that fails or
    times out counts as a touch. Deciding before the feature exists keeps creation one undoable step
    and the preview in its final colour from the first frame.
  - The panel's Body list is `Document::bodies_before_in` (every body standing before it in the
    evaluation, a separating feature's pieces in place of its own id; every body list and
    last-body fallback in a panel or tool reads the `_in` forms, and body labels come from
    `Document::body_label`). The Result list switching from New body to a target takes
    `solid_tools::default_target` (the shown standing body, else the last shown body before the
    feature, else the last body), so for a sketch on a face, switching Result away and back keeps
    the body detection chose. `SketchEditing` holds at most one open solid
    feature, never with an edited sketch; `editing::Context` carries both to the scene and
    availability checks.
- With regions selected (`Pickable::SketchRegion`, `app-sketching.md`), a new extrusion or revolve
  chooses them (`solid_tools::selected_regions`). With curves of the sketch selected that close up, it
  chooses the regions whose anchor lies inside them, even-odd, adding them to any selected regions
  (`solid_tools::with_selected_outline`, a revolve leaving its axis line out), so a rectangle
  overlapping a circle sweeps the rectangle and their overlap. Curves that do not close and no selected
  region sweep every region.
- An open feature's tree row is its property panel; every change is one `SetFeatureKind`, checked
  before it is offered. Regions are fills on the front layer, so the see-through preview never covers
  them; `Pickable::Region` clicks add or leave out, turning `RegionChoice::All` into explicit keys.
  `Command::ClearChosenRegions` (Alt+Shift+R, the panel's Clear, palette; `solid_tools::clear_regions`,
  on the open feature else the tree's row) chooses none in one undoable change; the feature then waits
  for regions (`MissingInput::Regions`). `Command::SelectAllRegions` (no default key, the panel's
  Select all beside the chosen count, palette; `solid_tools::select_all_regions`, same targets, a wall
  or a feature already taking all refused in words) takes every region as one undoable change by
  setting `RegionChoice::All`, the document's whole-sketch choice, so a closed region drawn later is
  taken too and holes stay holes. While a solid feature is open, a sketch row's context menu offers
  Take all regions of that sketch (`solid_tools::take_sketch_regions`: the same sketch selects all,
  another switches the feature to it with every region, as the panel's Sketch list does through
  `solid_panel::with_sketch`). Shift+click on a region adds as before. Double-clicking a face opens the
  feature that made it.
- The regions offered, picked and filled are the sketch's `regions` (`selection::offered`), which on
  a sketch placed on a face are the pieces the face's edges cut them into (`document.md`), so a
  window of the face inside a circle is a piece of its own. Which are chosen comes from
  `selection::Offered::chosen` (`SketchResult::chosen_keys`), never from resolving references
  against the offered list in the app: a choice of whole regions made before lights every piece
  within them, and the first click on one turns it into the pieces. `body_reach` resolves
  `solid.regions()` through `SketchResult::chosen_regions` when a sketch result is present (so
  chosen pieces reach accurately) and evaluates partial revolves (`OneSide`, `Symmetric`, `TwoSides`)
  as well as full turns.
- Under Result, a new body offers Separate pieces (`solid_panel::SEPARATE_PIECES`, One body or A body
  each, `Pieces::words`; `solid_tools::pieces_change`, one `Edit::SetFeaturePieces` checked first, so
  `PiecesInUse` is offered disabled with its reason). New extrusions and revolves
  (`solid_tools::create`, from `Starts::pieces`) and sweeps (`sweep_tools::create`) start with
  `Model::new_body_pieces`, the New bodies from separate pieces preference (`app-files.md`), adding the
  edit to the creating transaction when it is A body each.
- Each extrusion side has an end kind; one that cannot apply is offered disabled with the reason on
  hover. Up to face takes the selected face or plane captured where the extrusion sits in the tree
  (`solid_panel::selected_target`, through `datum_tools::plane_reference`), or one selected curved face
  as an `UpToSurface` end (`sketch_placement::surface_at`), each refusal saying why; with nothing
  selected (`SolidChangeError::selects_nothing`) it starts choosing in the view, and so do Along,
  Turn up to and Start on face, while any other refusal (a plane made later, a curved face where
  only a flat one fits) is the disabled option's reason.
  - Up to body (`solid_panel::UP_TO_BODY`) takes the one body selected (any pickable of it, through
    `selected_body`, made before the extrusion), keeping the offset; with nothing selected it starts
    choosing a body in the view (`Slot::ExtrudeBody(side)`, which hovers and picks whole bodies),
    and its row (the end's Up to caption) names the body with Use selected or Choose in the view
    (`body_end_change`, refusing the body it already runs up to).
  - A removing or intersecting extrusion whose end distance reaches past `FAR_PAST_THE_BODY_TIMES` the
    box diagonal of the bodies it cuts, as seen at the extrusion, gets an info callout
    (`solid_panel::FAR_PAST_THE_BODY`) whose Cut through all (`CUT_THROUGH_ALL`) switches that end to
    Through all in one change.
  - An end Up to next, Up to face, up to a curved face or Up to body has an offset field
    (`solid_panel::END_OFFSET`, key `<side>-offset`; any sign, negative stopping short, zero
    clearing), kept when the end switches between them or takes another face or body. Its
    on-screen arrow stands only where the face reached is flat, so an Up to body end has none.
- Direction row (`solid_panel::SQUARE`, `ALONG`): Along takes the one selected edge, axis, round face or
  sketch line (`datum_tools::only_axis`), else chooses one in the view (`Slot::ExtrudeDirection`), with
  a button back to square; an extrusion along a direction shows reach arrows oriented along
  `displayed_axis` (with positive dot against the sketch normal, omitted only if lying in the sketch
  plane) and offers every end kind as a square one does.
- An extrusion's and revolve's Start row (`solid_panel::start_rows`): the sketch plane with a Start
  offset field (key `start`, zero clears), or Face or plane, taken like an end
  (`solid_panel::start_change`, `Slot::StartPlane`). An extrusion then has a Taper field (key `taper`,
  below `MAX_TAPER_DEGREES` either way, `Rule::Taper`; zero clears), square to the sketch or along a
  direction alike.
- A Fill switch (Solid, Thin wall) under Regions turns the sweep into a wall of the sketch's curves
  (`solid_tools::with_wall`, `DEFAULT_WALL_THICKNESS` centred; a revolve's Profile switch is hidden and
  its side cleared), with Thickness (key `wall-thickness`) and Wall (Inside, Outside, Centred); Regions
  then only says the wall follows every curve. A new extrusion or revolve of every region of a sketch
  whose curves enclose nothing starts as a thin wall, and such an unused sketch is one Extrude guesses
  (`solid_tools::is_open_profile`).
- While an extrusion is open (nothing being chosen in the view), each end set by a distance has a
  reach arrow (`reach_handles.rs`, `Handle::Reach`) at that end over the middle of the bounds of the
  regions it sweeps (`reach_handles::swept_bounds`: the chosen regions, else the whole sketch, as
  for a thin wall), measured from where the extrusion starts (`reach_handles::start_offset`; for a
  start face or plane `displayed_start_offset`, resolved on the body as the feature sees it),
  pointing the way that side runs, in `ScenePalette::handle` at the move arrows' size, left out when
  pointing at the eye. A symmetric extrusion has one, on its forward side, whose drag grows the
  whole distance twice as fast. It drags like a move arrow (`manipulator.rs` holds both behind
  `Manipulator` and `Manipulating`): in steps counted from the grabbed value
  (`handle_snap::stepped_from`; the turn, value and place handles round the same way). Until the
  pointer's ray differs from the one that grabbed the handle, `Manipulating::follow` does nothing,
  so pressing without moving changes nothing: no snap and no clamp. Dragging snaps to geometry
  (Ctrl drags freely; Value handles below), previewed with the distance beside the pointer, committed on release as one edit
  setting a measured distance of at least one step, dragging back through the start flips it
  (below). Arrows follow a typed distance's preview (`Model::draft_kind`,
  `Model::shown_parameters`).
- While a revolve turning by angles is open, each end set by an angle has an arrow
  (`turn_handles.rs`, `Handle::Revolve`, `TurnEnd`) at the middle of `revolved_bounds` (the chosen
  regions and `AxisSide`, falling back to the farthest corner when the centroid lies on the axis)
  turned about the axis to that end, with per-grip `per_point` scaling and `END_ON` sight culling:
  positive angles sweep toward the sketch normal, a reversed one-sided turn the other way, a
  symmetric turn shows its forward half and drags the total twice as fast, two angles an arrow each.
  A drag follows the pointer's angle about the axis in the plane square to it, unwrapped past half a
  turn (a ray within `EDGE_ON_FACING` of that plane, such as a view square to the sketch, takes the
  angle of the ring's point nearest the ray instead, the one nearest the last angle while dragging,
  `Swing::degrees_near`), in steps of `STEP_DEGREES` (Ctrl free) or snapping onto a point (Value
  handles below) between one step and what the full turn leaves beside the other angle. A one-sided
  turn's arrow dragged back past its sketch turns the other way (`TurnDrag::limited` keeps the sign,
  the release writes the magnitude and flips `reversed`, the readout adds "reversed"). A revolve
  starting off its sketch plane turns profile and axis shifted along the normal by the start, so its
  arrows stand and turn there (`start_offset`).
- A negative one-sided extrusion distance flips the extrusion instead of being refused
  (`Rule::FlipWhenNegative`, which refuses only zero; every other extrusion distance keeps
  `Rule::AboveZero`, so symmetric and two-sided sides still say to enter a value above zero). The
  field's value is stored as its magnitude (`reversing::unsigned`: a leading minus is dropped, `-5`
  to `5`, `-depth` to `depth`, any other expression wrapped as `-(width - 30 mm)`, never baked to a
  number, so parameters and units are kept) and the extrusion reversed
  (`reversing::flipped_by_body`): an Add or Remove then takes its operation from where the reversed
  sweep goes, judged by `body_reach::reaches` on the target body as it stood before the feature
  (`Evaluation::standing_before`) under one `REACH_BUDGET`: into the body it removes, apart from or
  only touching it it adds, so an addition lying inside its body (a second extrusion of the sketch
  that made the body) dragged back out keeps adding. When that cannot be told (`Verdict::Unknown`)
  an Add becomes a Remove and a Remove an Add (`reversing::flipped_extrude`); a New body or an
  Intersect only reverses. The reach arrow's drag works the flip out once, as it begins
  (`ReachDrag::flipped`). It is one "Edit <feature>" change with an info notice naming what happened
  (`reversing::announcement`, "<feature>: reversed and switched to Remove; a negative distance cuts
  the other way"), and the typed preview shows the same before Enter since the draft is that
  transaction. The panel's field judges the reversed sweep once per typed value on a thread
  (`flip_verdicts::Judging`, a `reversing::ReversalQuestion` answered with `body_reach::reaches`
  under `REACH_BUDGET`, kept in egui data per feature and keyed by the revision, the evaluation and
  the reversed extrusion): nothing on the UI thread waits for it: the preview shows nothing new until the
  verdict arrives and the field then redrafts (`field::ask_redraft`), and an Enter that comes first
  is held (`feature_fields::Pending::Waiting`, the field keeps its text and shows
  `WAITING_FOR_VERDICT`) and applied in the frame the verdict arrives, with the same verdict the
  preview used; it is dropped if the document revision changed, the field was edited or focused
  again, or the row was not drawn for a few frames meanwhile. Three places commit a typed distance and all flip: the panel's Distance field
  (`solid_panel::end_rows`), the value label on the model (`feature_values::change`) and a value
  typed over the reach arrow (`reach_handles::typed`), the last also writing the magnitude into a
  named distance's parameter. The flip happens once, when the value is typed; a parameter later
  turning the distance negative does not flip again but fails the feature with the kernel's message
  to enter a distance above zero or flip the direction. The reach arrow dragged back through its
  start flips the same way (`ReachDrag::limited` keeps the sign of a one-sided drag, the readout
  adds "reversed" or "reversed and switched to Remove"); the other ends stay at least one step. A
  typed revolve angle has no such flip: its rules (`Rule::Turn`) refuse a negative angle and Reverse
  direction turns it the other way; only its arrow dragged back flips it.
- A drag never drops a name a field holds (`manipulator::Held`, read from the field's caption as its
  `ParameterOwner`, captions shared with the panels: `solid_panel::DISTANCE` and others,
  `move_panel::distance_caption`, `turn_caption`, `ANGLE`). A plain number is replaced by the measured
  value; the field's own named value (`h = 20`) keeps the reference and the drag edits the parameter's
  expression (`Edit::SetParameterExpression`, same "Edit <feature>" change,
  `manipulator::keeping_names`); a value using any other parameter, directly or through its named value
  (`h = depth * 2`), is driven: its handle does not drag and its hover says what drives it
  (`Manipulator::driven`, `words`). A ring that rewrites all three turns is driven when any is.
- Reverse the direction (`Command::ReverseDirection`, palette, no default key;
  `reversing::reverse_change`, in `feature_tree::feature_commands`' changes) acts on the open
  feature, else the tree's current one, doing what its panel's reverse control does (an extrusion's
  one-sided end, a revolve's one-sided or up-to turn, a hole, a primitive not centred on its place,
  a pattern's first direction, a mate's facing or side, a split's kept side, a coil, helix or rib's
  side or way, a draft's pull direction, an emboss's raised/recessed form, or an asymmetric/angle
  chamfer's measured face) as one "Reverse <feature>" change. An extrusion or revolve running both
  ways, a full turn and an equal chamfer (`EqualChamfer`) are refused in words, an angle or point
  mate saying it has no side (`ReverseError::MateHasNoSide`); other kinds
  `ReverseError::NothingToReverse`.
- A revolve can also take two angles (refusing a pair turning more than a full turn), turn Up to
  next (`solid_panel::TURN_UP_TO_NEXT`, offered disabled with `UpToNextNeedsABody` for a new body),
  or turn Up to face (`solid_panel::TURN_UP_TO`): the selected flat face or plane (`UpTo`), else a
  selected curved face (`UpToSurface`, `selected_surface` as an extrusion's end), else choosing in
  the view (`Slot::RevolveTarget`); a curved face shows as a reference row with its picker. Up to
  body (`solid_panel::TURN_UP_TO_BODY`) takes the one body selected (`selected_body`, made before
  the revolve), else starts choosing a body in the view (`Slot::RevolveBody`, which hovers and
  picks whole bodies), and its Up to row names the body with Use selected or Choose in the view
  (`revolve_body_change`, refusing the body it already turns through). Up to next, Up to face and
  Up to body keep their Reverse direction row (`reverse_turn_row`) and take an angle offset field
  (`solid_panel::END_OFFSET`, key `turn-offset`, `turn_offset_row`; any sign, zero clearing), kept
  when the end switches between the kinds or takes another face or body. Its Profile switch (Whole, One
  side) keeps one side of the axis, starting from the side holding more of the chosen regions' area
  (`solid_panel::larger_side`), with Keep the other side of the axis to swap.
- A removal's panel lists under Body the other bodies it Also cuts, each with a stop button, and an Add
  another body list of `bodies_before` not yet cut; switching away from Remove from body drops them
  (`solid_tools::with_operation`).
- The Body row and the Also cuts rows each have a picker under them (`Slot::OperationBody`,
  `Slot::AlsoCutBody`): Use selected takes the one body of the selection made before the feature
  (`solid_panel::operation_body_change`, `added_cut_bodies`, refusing several, one made later, the
  body already changed and a feature that cuts no further bodies, in `SolidChangeError`), and Choose
  in the view takes a body by a click on any of its faces (`toggled_cut_body` for Also cuts, which
  keeps choosing and leaves a clicked body out again; the Body slot is a single click). Both light
  the hovered body whole as Mirror's body slot does (`viewport::chooses_bodies`).

## Sweep

- `Command::Sweep` (`sweep_tools.rs`, `Offers::sweep`) makes a `SolidFeature::Sweep`, so it opens,
  chooses regions, previews, cancels and takes its Body rows as an extrusion does.
- `sweep_tools::source` reads the selection in pick order: the profile is the edited sketch, else
  a selected region's sketch, else the first sketch of selected curves that has regions when
  another sketch's curves or edges are selected too, else the one sketch of selected curves when it
  has regions, else the last shown sketch with regions no feature sweeps (`guessed_profile`); its
  selected regions or closing curves choose regions as an extrusion's do
  (`solid_tools::with_selected_outline`). The path is the selected curves of one other sketch
  (`is_path_curve`: any curve but a reference, construction ones too), the selected edges of one
  body, or one selected helix (`Pickable::Datum` of a `Helix`, `sweep_tools::helix_path`); mixing
  them, curves of two other sketches, edges of two bodies or a helix with anything else
  (`SweepError::HelixAndOthers`) is refused in words.
- A new sweep adds to the path edges' body, else the body of selected faces, else is a new body;
  it hides the profile's sketch but not the path's, whose curves stay clickable. With no path it
  opens choosing one (`Slot::SweepPath`).
- Panel: Sketch, Regions, Path (`path_words`, "2 curves of Path", a helix by its name; Use selected
  replaces it, `selected_change`; Choose in the view; the cross clears it), Orientation
  (`SQUARE_TO_PATH`, `PARALLEL`, a segmented choice that becomes a list when narrow), Twist
  (`solid_panel::TWIST`, any angle, keyed `("solid-field", "twist", feature)`), End scale
  (`END_SCALE`, a plain number above zero, keyed `"scale"`; both captioned for parameter owners by
  `solid_panel::captioned`), a "Row n at fraction", "Row n twist" and "Row n scale" per row of the
  twist and scale table (`shape_law_rows`, keyed `law-<n>-<field>`, with add (`ADD_SHAPE_ROW`,
  halfway between the last row and the end at the even law's twist and scale there, so adding
  changes nothing) and remove-last (`REMOVE_SHAPE_ROW`) buttons, up to `MAX_SHAPE_ROWS`) and Body.
  While choosing the path each click toggles a curve or edge (`toggled_path`: the same sketch or
  body toggles, another starts a new path; a click on a helix makes it the path) and choosing goes
  on until Escape (`reference_picking::click` keeps every `Slot::keeps_choosing` slot). With no path
  it waits (`MissingInput::Path`). Edges are captured in the body as the sweep sees it
  (`Evaluation::body_result_seen_by`, else as shown).
- It has no arrows; Reverse direction refuses it (it follows its path from the profile)
  and `body_reach` decides nothing for it.

## Pipe

- `Command::Pipe` (Alt+Shift+I, `pipe_tools.rs`, `Offers::pipe`; Solid group menu, Model menu,
  palette, `view_menu::SKETCH_TOOLS`) makes a `Pipe` of `DEFAULT_SIZE` round, solid, with a
  `DEFAULT_BEND` radius, and opens it. `pipe_tools::source` takes the selected path curves of one
  sketch (`sweep_tools::is_path_curve`), edges of one body or one helix in pick order, refusing a
  mix, two sketches or two bodies in words (`SweepError::SeveralSketches`, `CurvesAndEdges`,
  `PathEdgesOfSeveralBodies`); along edges it adds to their body, else it is a new body. With
  nothing selected it opens choosing its path (`Slot::SweepPath`) and waits (`MissingInput::Path`).
- The path is chosen and toggled as a sweep's (`sweep_tools::selected_path`, `toggled_path` with no
  profile sketch to leave out; `reference_picking::change` routes `Slot::SweepPath` of a `Pipe` to
  `pipe_tools::path_change`).
- Panel (`pipe_panel.rs`): Path as a sweep's, Section (`PipeShape` Round, Square, Triangle,
  segmented), the size captioned by `pipe_size_name` (Diameter, Width, Side length), Wall (Solid,
  Hollow; Hollow sets `DEFAULT_WALL` and shows Wall thickness), Bend radius (zero or more) and the
  shared Result and Body rows (`feature_fields::body_operation_rows`, which the primitive panel
  uses too). Fields are keyed `("pipe-field", feature, "size" | "wall" | "bend")`. Reverse direction
  refuses it. Its value arrows (Value handles) stand at the pipe's start section and first corner,
  placed from `caditor_document::pipe_stand` (the path as the pipe walks it, through the kernel's
  `pipe_stand`: the section plane and the first sharp corner, whether or not the bend rounds it),
  so they also stand when the pipe itself fails.

## Loft

- `Command::Loft` (`loft_tools.rs`, `Offers::loft`; Solid group menu, Model menu, palette,
  `view_menu::SKETCH_TOOLS`, no default key) makes a `Loft`, Smooth, and opens it.
  `loft_tools::source` reads the selection in pick order: each selected region
  (`Pickable::SketchRegion`) or curve of a sketch with regions names that sketch's profile (a
  region chooses it, a curve takes the whole sketch), the first per sketch counting, and each flat
  face (`sketch_placement::is_flat`) is a profile too (`loft_tools::Pick`); the first
  other pick giving a point (`datum_tools::point_reference` at the bar) is the end; the one body
  of selected faces is added to, else it is a new body. A face profile becomes, in the same
  transaction, a hidden sketch on the face holding its boundary edges projected
  (`loft_tools::face_sketch`, as `solid_tools::create_on_faces` makes an extrusion's), named
  "<loft> profile N" by the first number free (`face_sketch_name`), so the profile follows the
  face. With two rows or more the profile sketches are hidden in the same transaction; with fewer
  it opens choosing profiles (`Slot::LoftProfiles`) and waits (`MissingInput::Profiles`).
- `Slot::LoftProfiles` keeps choosing: a click on a curve of a sketch adds it at the end or, when
  the sketch is a profile, leaves it out; a click on a region adds it, takes that region instead of
  the profile's, or leaves out the same region (`loft_tools::profile_change`); a click on a flat
  face adds a face sketch inserted just before the loft (`TransactionBuilder::inserting_at` its
  index, the face attached as seen there) and the profile, one "Edit <loft>" step
  (`loft_tools::with_picks`, which Use selected also takes when faces are among the picks, in pick
  order); a face profile is left out with its panel button. While it is chosen
  `editing::Context::choosing_profiles` makes shown sketches' regions pickable
  (`Context::picks_shown_regions`). `Slot::LoftEnd` takes one point as a point pattern's base does
  (`loft_tools::end_change`).
- Panel (`loft_panel.rs`): Profiles (a numbered line per profile, `loft_tools::profile_words`, with
  move earlier, later and leave out buttons; Use selected replaces them in pick order, Choose in the
  view), Closing (`loft_panel::CLOSING`, segmented Open, Closed; `loft_tools::with_closing`
  closing drops the end point and square ends), Ends at (open only: Its last profile, or the
  point, `describe_point`, with Use selected, Choose in the view and the cross; taking a point drops
  a square end), Sides (`segmented` Smooth, Ruled; Ruled drops square ends, `with_skin`), Start and
  End (Smooth open lofts, End only without an end point: segmented Free, Square; Square sets weight
  1 and shows Start weight or End weight, a plain number above zero keyed
  `("loft-field", feature, "start" | "end")`) and the shared Result and Body rows
  (`feature_fields::body_operation_rows`). Reverse direction refuses it. It has no arrows.

## Coil

- `Command::Coil` (no default key, `coil_tools.rs`, `Offers::coil`; Solid group menu, Model menu,
  palette) makes a `Coil` of `DEFAULT_DIAMETER` and a round `DEFAULT_SECTION` wire, five turns at a
  pitch of 5 mm, centred, counter-clockwise, as a new body, and opens it. `coil_tools::source`
  takes the one axis the selection names (`datum_tools::only_axis`: principal, datum or coordinate
  system axis, straight edge, round face or sketch line; several refused); with none it winds round
  Z and starts choosing its axis (`Slot::CoilAxis`, prompt saying Escape leaves it there), as a
  primitive chooses its place.
- Panel (`coil_panel.rs`): a description, Axis (`feature_fields::axis_row`, the model axes listed,
  Use selected and Choose in the view through `coil_tools::axis_change`) with Reverse direction,
  Sized by (Turns and pitch, Height and turns, Height and pitch; `coil_tools::sized_by` keeps the
  typed expressions both choices share and writes the new one from `evaluated_span`, rounded to a
  millionth) and its two fields, Diameter, Section (Round, Square) and its size captioned by
  `coil_size_name`, Position (Inside, Centred, Outside), Taper (`Rule::CoilTaper`), Turning
  (Counter-clockwise, Clockwise) and the shared Result and Body rows. Fields are keyed
  `("coil-field", feature, "diameter" | "size" | "taper" | "turns" | "pitch" | "height")`, turns
  under `Rule::CoilTurns`. Reverse direction (`reversing.rs`) flips `reversed`. Its value arrows are
  `Measured::CoilDiameter`, `CoilSection`, `CoilPitch` and `CoilHeight` (`value_gauges.rs`, listed
  there).

## Helix

- `Command::Helix` (no default key, `helix_tools.rs`, `Offers::helix` from `coil_tools::source`;
  Reference group menu, Model menu, palette) makes a `Helix` of `coil_tools::DEFAULT_DIAMETER`, five
  turns at a pitch of 5 mm, counter-clockwise, and opens it; with no axis selected it winds round Z
  and starts choosing one (`Slot::HelixAxis`), as a coil does. It makes no body.
  `Command::FlatSpiral` (Flat spiral, beside it in the same places, `helix_tools::create_actions`
  with `HelixKind::FlatSpiral`) makes the same feature as a flat spiral named "Spiral N"
  (`helix_tools::title`).
- Panel (`helix_panel.rs`): a description (`SPIRAL_DESCRIPTION` for a flat spiral), Shape (`SHAPE`,
  Helix or Flat spiral, `helix_tools::with_kind`, which first sizes it by turns and pitch so a
  height never becomes an outer diameter), Axis with Reverse direction, Sized by and its two fields
  (a flat spiral's height field captioned `OUTER_DIAMETER`, its sizings "Outer diameter and turns"
  and "and pitch", resized by `helix_tools::spiral_span` through `coil_tools::resized_length` since
  its turns are the outer minus the inner radius over the pitch), Diameter (`INNER_DIAMETER` for a
  flat spiral), Taper, Pitch (`PITCH_LAW`, Even, Progressive or Table,
  `helix_tools::with_progression` starting the final pitch at twice the evaluated pitch, and while
  progressive Final pitch, `Rule::AboveZero`; `with_pitch_table` starting two rows, the pitch at
  half the turns between the ends and twice it at all of them (`covered_turns`), clearing the final
  pitch, and while tabled a "Row n at turn" and "Row n pitch" field per row, `Rule::AboveZero`, with
  add (`ADD_PITCH_ROW`, halfway between the last row and the end of the covered turns at the last
  pitch, or, when the last row already stands at that end (as the starting table's does) and a row
  past it would fail, inserted halfway between the last row and the one before it (the start at the
  start pitch) at the pitch the line between them has there, `row_before_last`, so the shape stays;
  up to `MAX_PITCH_ROWS`) and remove-last (`REMOVE_PITCH_ROW`, keeping one) buttons;
  `with_progression` clears the table, closing the ends leaves it) and Ends (`ENDS`, Open or Closed,
  `helix_tools::with_closed_ends` setting `ClosedEnds::default`, and while closed End turns,
  `Rule::ZeroOrMore`, End pitch and End change, `Rule::AboveZero`; Taper and Ends are left out for a
  flat spiral and `with_kind` drops the ends switching to one, while Pitch stays, with its Final
  pitch and rows, and sizes the spiral by its outer diameter; `sized_by` resizes through
  `span_with_pitch` with `helix_tools::evaluated_plan`, a flat spiral's through
  `helix_tools::spiral_span` over the same plan with no ends), Starts at (`STARTS_AT`: a
  `Slot::HelixStart` picker for a corner, round edge, sketch point or datum point made before the
  helix, `datum_tools::only_point`, through `helix_tools::start_point_change`; its remove button,
  `with_start_point(None)`, returns to the typed angle; a point on the axis is applied and fails the
  helix in words, the kernel never sees it), Start angle (`helix_panel::START_ANGLE`, any angle,
  shown only while no point is chosen) and Turning, built like the coil's
  (`coil_panel::length_fields`, `with_length_value`, `turning_hover`; `helix_tools::sized_by`
  through `coil_tools::sized_length`). Fields are keyed `("helix-field", feature, "diameter" |
  "taper" | "start" | "turns" | "pitch" | "height" | "end-turns" | "end-pitch" | "end-change" |
  "final-pitch")`. Reverse direction flips `reversed`. Its value arrows are the coil's
  `Measured::CoilDiameter`, `CoilPitch` and `CoilHeight` (Value handles).
- The scene draws a built helix like a datum (`Builder::helix`: `helix_tools::points`, 64 per turn,
  as reference-layer lines in the datum colour, widened when open, tinted when failed), picked as
  `Pickable::Datum` of the helix (`Pickable::is_available` asks `helix_tools::is_built`, never
  while a sketch is edited); it hides with the datums (`visibility::Kind::Datums`) and counts in
  fitting. A sweep or pipe takes it as its path (Sweep, Pipe above).

## Rib

- `Command::Rib` (no default key; `rib_tools.rs`, `Offers::rib`; Solid group menu, Model menu,
  palette, `view_menu::SKETCH_TOOLS`) makes a `Rib` of `DEFAULT_THICKNESS`, symmetric, and opens
  it. `rib_tools::source` takes the sketch of the selected curves or regions, or a sketch row chosen
  in the tree (refusing several sketches, one made at or below the bar, or one whose curves close
  on themselves, `is_rib_path`); with none it takes the newest sketch above the bar nothing later uses
  that qualifies. The body is the one chosen in the tree or selected, else the body the sketch is
  attached to, else the newest standing body; no body refuses it (`NO_BODY`).
- A sketch attached to a face starts square to it (a web), any other parallel (a rib).
  `rib_tools::facing_body` sets `reversed` from `caditor_document::rib_facing` (rays from the
  curves along both ways: the nearer side meeting the body), on creation and when Direction
  changes, reading the body as the rib sees it.
- Panel (`rib_panel.rs`): Sketch (combo of the sketches above, those not `is_rib_path` refused in
  words, with an Edit the sketch icon button), Direction (Parallel to sketch, Square to sketch,
  segmented), Thickness (keyed `("rib-field", feature, "thickness")`), Side (One side, Other side,
  Symmetric, each hover saying which side for the direction), Draft (`DRAFT`, either direction, keyed
  `("rib-field", feature, "draft")`, `Rule::RibDraft`: 0° up to below `MAX_RIB_DRAFT_DEGREES`),
  Free ends (`ENDS`: Straight on, Round the arc, segmented, `rib_tools::with_ends`, either
  direction), a reverse checkbox worded for the direction (`REVERSE_FILL`, `REVERSE_DIRECTION`),
  and Body (bodies before it). It is not `modifies_body`, so the view shows the ribbed body while it
  is open. Reverse direction flips `reversed`. Its value arrow is `Measured::RibThickness`
  (`value_gauges.rs`, listed there).

## Fillets, chamfers and shells

- Fillet, Chamfer, Shell, Offset face, Move face, Delete face, Draft, Replace face and Split face
  start before anything is selected when one body stands shown (`body_selection::standing_bodies`):
  the source names that body with no edges or faces (`blend_tools::edges_clicked_after`,
  `shell_tools::selected_faces`, `offset_face_tools::faces_of_one_body` and `only_body`,
  `replace_face_tools::selected_faces`, `split_face_tools::source`), the feature opens in the
  waiting state the document already has (`MissingInput::Edges`, `FacesToMove`, `FacesToDelete`,
  `FacesToDraft`, `FacesToReplace`, `FacesToSplit`; a shell with no open face is a closed hollow)
  and its edges or faces are clicked in the view after. The first face clicked gives what a selected
  face would have: a waiting draft whose neutral plane is still the one it started with takes
  `default_neutral` of that face (`draft_tools::with_faces`), and a waiting split face with nothing
  to split along starts `Slot::SplitPlane` (`split_face_tools::first_face_actions`, routed before
  the other face toggles). With several bodies shown they refuse in words saying a lone body can be
  started first, with none they say to make or show one (`body_selection::NO_BODY_SHOWN`).
- Hole and Thread start the same way, but since the face decides what they are (a hole's hidden
  sketch, its datum point and plane on a curved face; a thread's face, name and size) no feature
  exists before it: the command waits for the face in the view (`HoleStart::ChooseFace`,
  `ThreadStart::ChooseFace`, `EditingCommand::AwaitFirstPick` with `FirstPick::Face`, the same
  state Mirror waits for its bodies in), the view prompting `first_pick::HOLE_PROMPT` or
  `THREAD_PROMPT` and a card at the end of the tree saying it waits for a face, with Cancel. The
  click (`first_pick::click`, routed by `viewport::pick_action`, the keyboard highlight too) runs
  the tool as if that face had been selected, so a hole on a curved face is made and placed as one
  selected; a face the tool refuses leaves a warning notice and goes on waiting. Esc, Cancel,
  opening a sketch or feature end it with nothing made; box selection and the view's menu are off
  meanwhile, and the guide opens on the tool's page. A hole guesses a sketch first, as before; only
  when none with points is found does it wait for a face.
- Fillet, Chamfer and Shell take the selected edges (or faces) of one body and create a feature
  that opens. Fillet and Chamfer also take selected faces, each standing for its boundary edges, and a
  lone body chosen in the tree for every edge of it (`blend_tools::selected_edges`, `Offers::blend`, an
  `EdgeSource` of edges picked one by one and `GroupSource`s; seams left out, each edge once, an edge on
  a selected face left to the face). The face (`FaceReference`) or body is stored as an `EdgeGroup` and
  expanded on every recompute (`document.md`), so an edge a later change adds is rounded too; the panel
  lists it as "All edges of <face>" or "All edges of <body>" (`blend_panel::group_row`). A click on an
  edge an `EdgeGroup` stands for (`blend_tools::toggle_edge`) replaces the group with its current edges
  less the clicked one's chain.
- A rule over a kind of edge (`EdgeRule`: convex, concave, made by a feature; `document.md`) is
  added from the panel's Add edges by rule list (`blend_panel::rule_row`: Every convex edge, Every
  concave edge, Every edge made by each earlier feature that made an edge of the body; one already
  taken is shown chosen; Convex and Concave matching no edge are disabled with the reason, and a
  feature matching none is not listed) and from the palette: Add every convex edge, Add every
  concave edge, Add every edge made by the selected face's feature (`blend_tools::add_rule`,
  `made_by_selected`, offered on the open or current fillet or chamfer, refused in words when taken
  or matching no edge, one undoable change). The panel lists it as "Every convex edge (12 edges
  now)" (`blend_panel::group_row`). Edges and openable faces (flat, cylinder, cone, sphere, torus:
  `openable_face`, `BodyFace::openable`) of the body before the feature (`BodyMeshes::body_before`)
  are `Pickable::BlendEdge` and `Pickable::ShellFace`, drawn as in Preview while open; a click
  toggles one, and opening a face drops its own thickness (`shell_tools::without_own_thickness`).
- Choose in the view on a fillet or chamfer first adds the edges selected in the view of its body
  and its selected faces as `EdgeGroup`s (`blend_tools::with_selected_edges`, one undoable change,
  edges already in a chosen chain and faces whose edges are all chosen skipped), then opens it. A
  selected edge or face that does not resolve on the body before the feature (one a later feature
  made) is left out and `SelectedEdges::notice` warns how many and why. A shell's, an offset face's, a move face's, a delete face's and an emboss's do the same with the
  selected faces of their body (`shell_tools::with_selected_faces`, openable faces only;
  `offset_face_tools::with_selected_faces`, `move_face_tools::with_selected_faces`,
  `delete_face_tools::with_selected_faces`, `emboss_tools::with_selected_faces`; already chosen
  skipped), the panels taking the selection through their `FacesRow`.
- A chamfer's Distances (Equal, Two, Angle; `blend_tools::FormChoice`) follow Shape: Two names the size
  First distance and adds Second distance (starting as the first), Angle adds an angle field (45 deg to
  start, refused at or past 180°, `Rule::ChamferAngle`), each previewed while typed, and either adds
  Measure from the other face (`flipped`). The palette has the same on the open feature or the tree's
  current one (`blend_tools::form_change`, `flip_change`), refused in words on anything but a chamfer
  and the flip on an equal one.
- A fillet's Sized by row (Radius, Chord; `FilletSizing`, `blend_tools::SIZINGS`) names the size
  field Radius or Chord length, keeping the number and its expression, which takes units and
  parameters like the radius. The palette has "Size the fillet by its radius" and "... by its chord
  length" on the open feature or the tree's current one (`blend_tools::sizing_change`), refused in
  words on anything but a fillet. The viewport arrow of a chord-sized fillet maps the chord through
  the same bisector position (`1/cos(a/2) - 1` of the radius, the radius being the chord over
  `2 cos(a/2)`), and `last_values` keeps only a radius as the starting fillet size.
- A shell's panel runs Open faces, Thickness, Own thickness, Walls, Body. Walls is a `segmented`
  Inside, Outside or Both sides (`shell_tools::side_change`, "Set the walls of <shell> to <side>").
  Own thickness lists each face given a thickness of its own as a value row captioned with the face
  (`feature_fields::expression_row_removable`, owned as `shell_panel::own_thickness_caption`
  ("Thickness of face N"), matching `Measured::ShellFaceThickness`, a remove button giving
  it the shell's thickness again); Choose faces starts `Slot::ShellOwnThickness`, which keeps
  choosing: each click on a face of the body (`shell_tools::own_thickness_click`, routed before other
  picking like `HoleAdd`) adds it at the shell's thickness or removes it, one undoable change each,
  an opened or unoffsettable face refused in a notice. The thickness arrow stands on the first opened
  flat face's rim pointing into the wall: inward for Inside, outward for Outside, outward at half
  scale for Both sides.
- Hovering a row of the edges, opened, moved, drafted, replaced, deleted or split faces in an open
  fillet's, chamfer's, shell's, offset face's, move face's, draft's, replace face's, delete face's,
  emboss's or split face's panel lights that edge or face (its pieces when split) as hovered
  (`widgets::removable_row_hovered`, `RowCache::preview`, handed to
  `ViewportState::preview_entities` each frame).
- A failed fillet's, chamfer's, shell's, offset face's, move face's, draft's, replace face's or
  delete face's row callout offers Leave this edge out or Leave this face out when the failure
  names one of its picks (`FeatureError::pick`, `document-recompute.md`): `leaving_out::listed`
  (taking `&Model`) finds that reference in the feature's list (a blend's explicit edges or any
  `EdgeGroup` via `blend_tools::grouped_edge`, a shell's opened faces then its own-thickness faces,
  a draft's faces then its own-angle faces) and `leaving_out::leave_out` returns the panel's own
  removal (or `blend_tools::toggle_edge` for `LeaveTarget::BlendEdge`, expanding the group into
  explicit edges without the failing one), one undoable change; leaving out an own-angle face of a
  draft drops it from both lists. Emboss and split face failures name the sketch or tool rather than
  a pick and offer none.
- Chains and opened faces stay in `BodyBefore::choice` until the references change; each panel's list
  stays in `PanelState::reference_rows` (`reference_rows.rs`) until the state before it or the revision
  changes.

## Offset face, Move face, Delete face, Emboss and Split face

- Offset face (Alt+Q) takes the selected faces of one body, any shape
  (`offset_face_tools::selected_faces`), and creates an `OffsetFace` of 1 mm that opens (faces in
  words with Leave this face out, a signed Distance, Move the faces tangent to these too as
  `tangent`). While open and computed, the result is drawn and its faces are `Pickable::ShellFace`s,
  moved ones in the selected colour (`FaceChoice::Moving`, `Builder::choosable_faces`, tangent chain
  included); a click moves a face or leaves it out; faces keep their keys across the feature. A
  failed or pending one shows the body before it with every face pickable.
- Move face (Alt+Shift+J) takes the selected faces of one body (`move_face_tools::selected_faces`,
  through `offset_face_tools::faces_of_one_body`) and any unique pre-selected axis, straight edge,
  round face or sketch line as its direction (`MoveFaceSource`), creating a `MoveFace` shifting 1 mm
  along that direction (else square to the first flat face) with no tilt, which opens: faces in
  words with Leave this face out, Distance, Direction, Tilt about, and (only while a tilt axis is
  chosen) Angle. Direction and Tilt about are axis rows (`feature_fields::axis_row`): a combo of
  Square to a flat face (`SQUARE_TO_FACE`, the first flat face chosen) or None: no tilt (`NO_TILT`)
  first, then the principal, datum and coordinate system axes before it, with Use selected and
  Choose in the view on `Slot::MoveFaceDirection` and `Slot::MoveFaceAxis` (any axis, straight edge,
  round face or sketch line, `move_face_tools::reference_change`). While open and computed it shows
  the result as an offset face does (`FaceChoice::Moving`, the moved faces keep their keys), a click
  moving a face or leaving it out (`move_face_tools::toggle_face`); failed or pending, the body
  before it with every face pickable. Its value arrows are the Distance and the Angle (Value
  handles).
- Draft (no default key; Model menu, palette, the right-click menu's face tools) takes the selected
  faces of one body (`draft_tools::selected_faces`, through `offset_face_tools::faces_of_one_body`)
  and any unique pre-selected neutral plane (`DraftSource`), creating a `Draft` of `DEFAULT_ANGLE`
  (3°) from that neutral plane else `caditor_document::default_neutral` (the floor beside the first
  face, pulling toward the faces), which opens: a description, Faces to draft in words with Leave
  this face out (distinguishing nothing drafted from every drafted face taking its own angle), Draft
  angle, Own angle, Neutral plane (`plane_selector::row` of `datum_tools::listed_planes` with the
  picker on `Slot::DraftNeutral`, any plane or flat face made before it, `draft_tools::plane_change`),
  Pull direction (the pull in words, `Toward +Z` when along an axis, and Flip the pull direction),
  Draft the faces tangent to these too, Split the faces at the neutral plane (adding Angle beyond,
  3° to start) and Body. Choosing a neutral plane points the pull at the faces again
  (`draft_tools::neutral_change`, `flipped_toward` on the body before it). Fields are keyed
  `("draft-angle", caption, feature)`.
- Own angle lists each face given an angle of its own as a value row captioned with the face
  (`feature_fields::expression_row_removable`, owned as `draft_panel::own_angle_caption` ("Angle of
  face N"), keyed `("draft-own-angle", feature, index)`; its remove button gives it the draft angle
  again, back among the faces). Choose faces starts `Slot::DraftOwnAngle`, which keeps choosing:
  each click on a flat, cylinder or cone face of the body (`draft_tools::own_angle_click`, routed
  before other picking like the shell's own thickness, queued as `Rerun::OwnAngle` while the body
  has no shape) gives it its own angle (the draft angle to start, also setting `default_neutral`
  when waiting for its first face) or takes it back, one undoable change each, another curved face
  refused in a notice. A face is in one list at a time: giving it its own angle takes it out of
  the faces, and a click while the draft is open (`draft_tools::toggle_face`) leaves a face out of
  either list or adds it to the faces. While open and computed it shows the result as a move face
  does (`FaceChoice::Moving`, the drafted faces of both lists and the tangent chain in the selected
  colour, `draft_tools::drafted_faces`); failed or pending, the body before it. Its value arrow is
  the Draft angle (Value handles), standing on the first flat chosen face, or with only round faces
  on the plane tangent to the first at the middle of its first edge.
- Replace face (no default key; Modify group menu, Model menu, palette, the right-click menu's face
  tools) takes the selected faces (`replace_face_tools::selected_faces`): the faces of the body
  picked first (or of the body with several faces picked when another has one) are replaced, and one
  more pick, a principal, datum or coordinate system plane or a face of another body
  (`replace_face_tools::target_reference` at the bar, a flat face through
  `datum_tools::plane_reference`, a round one through `sketch_placement::surface_at`), is the
  target; several such picks are `SeveralTargets`, refused in words. It creates a `ReplaceFace` with
  that target, or none (the feature then waits for one, opens choosing `Slot::ReplaceTarget` when
  faces are already chosen, and its callout starts `Slot::ReplaceTarget`), and opens: a description,
  Faces to replace in words with Leave this face out, Replace with (`plane_selector::row` of
  `datum_tools::listed_planes` with the picker on `Slot::ReplaceTarget`, any plane or face made
  before it, this body's included, `replace_face_tools::plane_change`) and Body. While open and
  computed it shows the result as a move face does (`FaceChoice::Moving`, the replaced faces in the
  selected colour, `replace_face_tools::replaced_faces`), a click replacing a face or leaving it out
  (`replace_face_tools::toggle_face`); failed or pending, the body before it.
- Delete face (Alt+Shift+Q) takes the selected faces of one body
  (`delete_face_tools::selected_faces`, through `offset_face_tools::faces_of_one_body`) and creates a
  `DeleteFace` that opens (faces in words with Keep this face; no values). While open and computed it
  draws the healed result with its faces `Pickable::ShellFace`s and, as an open shell does, the
  deleted faces of the body before see-through in the selected colour and still picked
  (`FaceChoice::Deleting`, `Builder::opened_faces`), so a click on a result face deletes it and a
  click on a see-through one keeps it (`delete_face_tools::toggle_face`). A failed or pending one shows
  the body before it with every face pickable, deleted ones in the selected colour.
- Emboss (Alt+Shift+Y) takes the selected faces of one body and the outlines or text of one earlier
  sketch, chosen by any of its selected curves, letters or regions or by a tree row
  (`emboss_tools::source`); with no face selected it takes the face a selected sketch is drawn on
  (its `FaceAttachment`), so writing text on a face and choosing Emboss is two steps; with faces
  selected and no sketch it opens choosing `Slot::EmbossSketch`. It creates an `Emboss` raising by
  the remembered depth (`Remembered::EmbossDepth`, 0.5 mm at first) that opens: faces in words with
  Leave this face out and Choose in the view (showing a combined face/region prompt when open with
  Chosen regions), Outlines (a combo of the earlier sketches, muted `None chosen` when unset, an
  Edit the sketch icon button, and Use selected on `Slot::EmbossSketch`,
  `emboss_tools::sketch_change`, which takes every region again), Regions (All closed or Chosen as
  an extrusion's, with the count, Select all, Clear and Choose in the view when closed;
  `emboss_panel::regions_row`), Form (Raise or Recess, a segmented row), a Depth that takes units
  and expressions, a Draft angle (`Rule::EmbossDraft`, 0° up to below `MAX_EMBOSS_DRAFT_DEGREES`;
  shown on flat and wrapped faces alike), and the Body. A new emboss has no draft. Regions of the
  sketch selected when Emboss is chosen are the ones chosen (`EmbossSource::regions`, else All).
  With none of the faces or the sketch chosen it waits (`FacesToEmboss`, `SketchToEmboss`), and with
  no region chosen `RegionsToEmboss`; the tree row offers to start `Slot::EmbossSketch` or open it.
  While open and computed it shows the result as an offset face does (`FaceChoice::Embossing`,
  chosen faces in the selected colour), a click embossing a face or leaving it out
  (`emboss_tools::toggle_face`); failed or pending, the body before it with every face pickable.
  Only while Chosen, the regions of its sketch are drawn as fills over the faces
  (`Builder::emboss_regions`, `Pickable::Region` with the emboss as `feature`, the same fills and
  colours as an extrusion's, `selection::region_sketch` finding the sketch) and a click chooses a
  region or leaves it out (`emboss_tools::toggle_region`, "Choose regions of <emboss>"); the
  palette's Select all regions and Clear chosen regions and the tree's Take all regions reach it
  through `solid_tools`. Its value arrow is the Depth (Value handles): it stands over the first
  chosen region on the face's plane, or on a wrapped emboss's cylinder or cone where the region's
  anchor lands (kernel `wrapped_stand`), pointing along the surface normal there, towards the axis
  for a bore.
- Split face (Alt+Shift+K) takes the selected faces of one body (`split_face_tools::source`) and,
  from the rest of the selection, a principal or datum plane or the curves of one earlier sketch
  (`split_tools::chosen_along`, faces left aside), else none (`SplitAlong::Unchosen`: the feature
  waits, `MissingInput::SplitAlong`, and opens choosing on `Slot::SplitPlane`), and creates a
  `SplitFace` that opens; what it drops is said in a notice. Split along has Use selected and Choose
  in the view on `Slot::SplitPlane`, as the palette's Split along selected does. For a sketch,
  Carried is `split_face_panel::SQUARE` or `ALONG` (as an extrusion's Direction row, through
  `split_face_tools::direction_change`, `Slot::SplitDirection`) or `WRAPPED` round the faces
  (through `split_face_tools::wrapped_change`, disabled with the reason unless the chosen faces lie
  on one cylinder or cone as the body before it stands, `on_one_unrolled_surface`; also
  `Command::WrapSplitCurves` on the open feature else the tree's row).
- A split face's pieces carry new names, so the result's faces are not the keys of the state before it:
  while open it always shows the body before it (`OpenView::Before`, `FaceChoice::Splitting`) with every
  face a `Pickable::ShellFace` and chosen ones in the selected colour, a click splitting a face or
  leaving it out, and over it the result's edges the body before lacks in the selected colour
  (`Builder::split_edges`), so the split lines preview.

## Primitives

- Box (Alt+B), Cylinder (Alt+Y), Sphere (Alt+U), Torus (Alt+Shift+U), Cone, Wedge and Prism (Model
  menu's Primitives group) each create a `Primitive` of the `DEFAULT_*` sizes of `primitive_tools.rs`
  (a cone to a point, a wedge sloping to an edge, a six-sided prism), a sphere and torus starting at
  their centre and the rest at their base's centre, and open it, previewed like an extrusion.
- With one plane, datum plane or flat face selected (`datum_tools::chosen_plane`; several refused), it
  stands there: on a face at its middle (`hole_tools::face_middle`) added to that face's body, on a
  plane at its origin as a new body. With none it stands on XY at the origin as a new body and starts
  choosing its place (`Slot::PrimitivePlace`, prompt saying Escape leaves it there): a click on a plane,
  datum plane or flat face places it where the pointer's ray meets it (`primitive_tools::place_click`,
  the ray handed to `pick_action`); the keyboard highlight places it at the face's middle or the
  plane's origin.
  A click or Activate on a face, edge or corner of the primitive itself can hold no place, so it
  leaves it where it is and selects as it would anywhere else (`ViewportState::leaves_primitive_place`,
  `primitive_tools::is_part_of`) instead of being refused as made after the primitive.
- Panel specifics: Shape switching takes the new shape's default sizes; Position X and Y (key
  `primitive-field`, `("at", index)`); sizes (`("size", index)`) each checked by its `SizeRule`
  (`Rule::AboveZero`, `ZeroOrMore`, or `Sides` for a count); Reverse direction is left out for Centre.
  Switching Result between joining (New body, Add) and cutting (Remove, Intersect) on a face reverses
  the direction to match (`primitive_tools::with_operation`); placing it again never changes the
  operation.
- While a primitive is open (and its place not being chosen), a hole's placement handles stand at its
  position on its plane (`place_handles.rs`, `displayed_plane`): the square drags it anywhere on the
  plane, the arrows along its X and Y, committed on release as one "Edit <shape>" change setting only
  moved positions to measured values, a named one through its parameter and a driven one not dragging
  (`manipulator::Held`).

## Hole

- Hole (Alt+O) with one flat face selected (no sketch edited, no sketch geometry selected, which wins)
  creates in one transaction a hidden sketch on that face holding one point and the hole: the point
  inside the face farthest from its edges and holes (`deepest_point`, a refined grid search over the
  sampled loops, ties to the middle of its bounds), with a notice saying how to move it
  (`hole_tools::create_on_face`). A face whose bounds' middle and 17 by 17 grid all miss it (a thin
  slanted L) is refused as `HoleToolError::TooThin`, in words of its own rather than as curved.
- With one curved face selected (`HoleStart::CurvedFace`, `hole_on_curve.rs`) the transaction also makes
  a hidden datum point at a spot on the face (its boundary's mean projected onto it) and a hidden datum
  plane touching the face nearest that point (`PlaneThrough::TangentAt`); the hidden sketch lies on that
  plane with its point at the plane's origin, so the hole drills square into the face; it opens choosing
  its place (`Slot::HolePlace`). Such a hole (`hole_on_curve::mount`) moves by rewriting the datum point
  to where the pointer's ray first meets the body (`SolidClassifier::first_crossing`), projected onto
  the clicked face, and the tangent plane to that face; its Placed on names the face and has no
  Position rows. Its placement handles (`place_handles.rs`, `Subject::Curved`) stand on the tangent
  plane at its foot (from the draft's evaluation while one is shown); a drag's point is projected onto
  the face (`hole_on_curve::moved_to`) and only the datum point moves.
- Otherwise it takes the sketch as Extrude does (edited, selected, or with nothing selected the
  opened or last one; else `HoleStartError::NothingToDrill`, or with nothing selected and no sketch
  with points to guess it waits for the face clicked next, see Fillets, chamfers and shells) and
  needs at least one layout point (`sketch.md`) or circle in it (`hole_centres`); its body is the
  one the sketch is attached to, else the one whose faces are selected, else the last body standing.
  It creates a plain blind hole of 6 mm by 10 mm, hides the sketch and opens the panel.
- Panel specifics: a size sets exact millimetre values, and typing any hole, counterbore or
  countersink size makes it Custom. Fit is the size's `fits` (Close, Normal, Loose, Tapped, Fine,
  Insert from M2 to M8); tapped ones add Pitch (when the size has several fine pitches), Thread form
  (Modelled, Cosmetic; `hole_tools::new_hole` makes new holes Modelled, the note under Fit says
  whether the bore is cut or drawn), Thread class, hand and length (Whole bore, To a depth, key
  `thread-depth`), an insert a note with its length and least wall. Style (Plain, Counterbore,
  Countersink, Stepped) takes the size's head dimensions when it has them, else defaults; Stepped
  starts from the counterbore and a step midway to the hole. Sized by Circles sets `CirclesAndHeads`
  and shows while the sketch has circles or the hole is sized by them. Depth (Blind, Through all, Up
  to next, Up to face) takes the face like an extrusion's end through
  `solid_panel::selected_target`, else chooses with `Slot::HoleTarget`; either up-to kind has the
  extrusion's Past the face field, key `end-offset`. A blind round hole has Drill point (a 118°
  cone, key `drill-point-angle`). The Sketch row's Edit the sketch enters it, hidden or not.
- The panel places the holes while the sketch reads as a placement (`hole_placement::read`): only free
  points, each held by nothing (free, optionally by a `HorizontalDistance` and `VerticalDistance` from
  the sketch origin, `PlacedHole::along`), by `Distance` constraints to at most `MAX_EDGES` projected
  lines, by a `Coincident` with the centre of one projected circle or arc (`Anchor::Concentric`), or
  projected itself from a point (`Anchor::At`: the hole's own point carries the source, since a
  sketch point cannot be construction and a second projected point would be drilled too). Every
  projection is a body's edge or corner, a curve or point of an earlier sketch, a datum or principal
  axis, a datum point or the origin (`places_holes`; sections and plane lines are not), each curve
  used by exactly one of those constraints. The placement lives wholly in the hidden sketch (no
  record added, the file format is the sketch's) and the hole follows its sources as any projection
  does. A sketch drawn otherwise is placed by editing it, Placed on then only naming its face.
- Placed on names the face the sketch lies on; while the sketch holds one point that is not projected
  and no constraint (`hole_tools::lone_point`) it also has Use selected or Choose in the view (`Slot::HolePlace`): a click
  on a flat face while choosing (`hole_tools::place_click`, routed by `pick_action` with the pointer's
  ray) puts the point where the ray meets the face's plane, the keyboard highlight or Use selected at
  the face's middle; a face other than the sketch's re-attaches the sketch there (`SetSketchPlacement`)
  and moves the hole to that face's body, all in one change. Add another hole (`hole_panel::ADD_HOLE`)
  chooses in the view (`Slot::HoleAdd`, staying on until Escape or Stop adding holes): a click on a face
  in the sketch plane (`solid_tools::same_plane`) adds a free point where the ray meets the plane, the
  keyboard highlight the spot of that face farthest from its edges and the other holes
  (`hole_tools::clear_spot`), each one "Add a hole to <hole>" change sharing size and depth
  (`hole_placement::added_at`).
- Several holes are each listed ("Hole n", with Remove hole n, `hole_placement::removed`, taking its
  point and anchors in one change and refusing the last). A free one has Position X and Y (key
  `("hole-position", feature, point, axis)`, previewed, one "Move <hole>" change,
  `hole_placement::positioned`): the point is set where the value puts it (`SetSketchEntity`), and a
  value using parameters is also held by a `HorizontalDistance` or `VerticalDistance` from the sketch
  origin holding the expression as a magnitude (negated on the negative side,
  `hole_placement::signed`, which also gives the field the expression back); a plain value typed over
  it drops that dimension. A value typed as `name = expression` is held through that dimension too,
  whether it kept one or adds one, since `positioned` treats the naming marker (`field::naming_marker`)
  as a parameter-using value and `substituting` reaches the added dimension; a negative named value
  refuses (`HolePlacementError::NegativeNamed`), as the marker cannot carry the minus sign. The
  square's typed "x, y" goes the same way.
- A hole held by edges or Concentric has no Use selected under Placed on (that takes only
  `hole_tools::lone_point` sketches) and no place arrows along x and y (see the last bullet of this
  section for its handles). One measured from edges has a Measured from row
  per edge or axis (`source_words`, Stop measuring from this edge or axis, `released`) and its
  Distance (key `hole-edge-distance`, previewed, one "Move <hole>" `SetDimension`). One centred on
  something has Concentric with and a Stop centring row (`unpinned` for a point). Place by offers
  From an edge (`Slot::HoleEdge(point)`, while fewer than two hold it and it is not centred) and
  Concentric (`Slot::HoleConcentric(point)`), each applying at once when the one selected item gives a
  change, else choosing in the view.
  - What a slot takes (`hole_placement::projected`): the one selected edge of a body (seen by the
    sketch, refused in the hole's own words when made after it), else a corner, a curve or point of an
    earlier sketch, a datum axis or point, a principal axis or the origin, projected into the hole's
    sketch by `projecting::projections_of` (the Project tool's, axes reaching across the shown
    bodies), which refuses later features and datum planes in words.
  - From an edge (`hole_placement::edge_change`) projects a line (a straight edge, a sketch line or
    an axis) as construction (`add_projected`) and adds a `Distance` from the point at its measured
    value in the model's unit, refusing in words a curved one, one square to the face, the same one,
    one parallel to the first, a centre lying on it, a third and a centred hole.
  - Concentric (`concentric_change`) projects a circle or arc as construction (drilling and sizing
    nothing), moves the point to its centre and adds the `Coincident` ("Make <hole> concentric with an
    edge"), or for a point moves the hole's point there and gives it the point's source ("Make <hole>
    centred on a point"), replacing whatever held the point, in one change. Two selected items that
    are each a corner of a body (one name to it) or a round body edge (`hole_placement::midway_between`,
    tried first) instead give the point a `ProjectionSource::Midway` of both ("Make <hole> centred
    between two points", `Anchor::At`), refusing in words two items not both corners or round edges
    (`NotMidway`) and two naming one place (`SameSpot`); its Concentric with row reads "The point
    midway between …" (`midway_words`).
- While a hole of one free point is open (nothing being chosen), its centre carries handles on the face
  (`place_handles.rs`, `Manipulator::Place`): a square to drag it anywhere on the face and an arrow
  along the sketch plane's x and y (`PlaceGrip`), in `ScenePalette::handle` at `ARROW_SHARE` of the move
  arrows' length. A drag follows where the pointer's ray meets the sketch plane, in steps (Ctrl free),
  previewed with Position X and Y beside the pointer and committed on release as one "Move <hole>"
  change; the handles follow the preview (`Model::draft_transaction`).
- Every other placement (`hole_placement::read`) has its handles in `hole_handles.rs`
  (`Manipulator::Holes`, `Handle::Hole(HoleGrip)`, standing where the place handles do and drawn,
  hit and cleared of value arrows the same way): a square on each free point
  (`HoleGrip::Square(point)`) and, on a point measured from edges, an arrow per `Distance`
  (`HoleGrip::Distance(constraint)`) standing at the point and pointing along the edge's normal away
  from the edge (`leaving`, read off the solved sketch of the draft's evaluation while one is
  shown); a point centred on an edge has none. A point measured from exactly one edge also has an
  arrow along that edge (`HoleGrip::Along(point)`, `running`) sliding it along it: the `Slide` runs
  on the edge's direction with no least value, and release commits one "Move <hole>"
  `SetSketchEntity` of the point (`hole_placement::slid`), the distance constraint untouched, so the
  solver keeps the distance. It is never driven (a point with edges has no origin dimensions) and
  takes a typed length, signed and with units or expressions, as the displacement from where the
  point stands along the arrow (the drag's readout "Along the edge", `hole_handles::sliding`), the
  same `slid` change. A drag is a `place_handles::Slide` (shared with `PlaceDrag`: a plane or a
  line, steps, Ctrl free, snapping to corners, edge middles and round centres, the arrow also kept
  at least one step from the edge) committed on release as one "Move <hole>" change: the square
  through `hole_placement::positioned` with the moved axes as measured values, the arrow as a
  `SetDimension` of that constraint's value or, for a named one, an `Edit::SetParameterExpression`
  (`manipulator::Held`, read from the panel's `EDGE_DISTANCE` caption). A free point whose origin
  dimensions each hold exactly one parameter (the expression negated or not, through parameters that
  are themselves just another parameter, down to one whose expression uses none:
  `hole_placement::driver`, the dimension holding the magnitude), with no parameter on both axes,
  drags by editing those parameters: `hole_placement::dragged` writes `Edit::SetParameterExpression`
  of the root parameter to the measured magnitude (negative when the chain is negated) for each
  moved axis and the point beside it, the dimension untouched, and the hover says "by changing
  <parameters>" (`Stand::driving`). A point whose dimensions hold anything else (a number, an
  expression, one parameter twice), and a distance using parameters, are driven: the handle does not
  drag, its hover names what drives it and typing opens no field. Typing over a square takes "x, y"
  and over an arrow a length at least zero, as the panel's fields do (`hole_handles::typed`). The
  hover names the hole ("hole 2") once there are several.

## Value handles

- A value arrow (`value_handles.rs`, `Handle::Value`, `value_gauges::Measured`) drags one value of an
  open feature as a reach arrow does (steps, Ctrl free, readout, one "Edit <feature>" change keeping a
  named value and refusing a driven one through `manipulator::Held`, each `Measured` naming its field's
  caption, shared with its panel through a constant). A `Gauge` holds where it stands: a `Track` (a
  line from a base along a direction, a `turn_handles::Swing` about an axis, or a
  `curve_track::CurveTrack`: points sampled along a curve, each at its position, joined by straight
  pieces and running on along the end pieces past either end, the arrow pointing along the piece
  under its foot and a drag taking the position nearest the pointer's ray) and a `Mapping` from
  value to distance or angle (`Linear` with scale and offset, so a diameter's rim moves half as fast;
  `Tangent` for a taper; `Reciprocal` for what a turn divides, a prism's sides and a spread curve
  pattern's count; `Cotangent` for a countersink's angle read off how deep its cone ends).
  `value_gauges::Builder` makes them from the shown kind (the draft's while previewed) and the body as
  the feature sees it (`handle_snap::before`), at most `MOST_GAUGES` per feature, for:
  - A blind hole's Depth (bottom of its first hole) and Diameter (along the sketch diagonal between
    the place arrows, at the level the bore starts under a counterbore, countersink or steps, across
    the side of a slot; not when sized by circles; dragging makes the size Custom). A counterbore's
    Diameter (its mouth) and Depth (down its wall, opposite the bore's arrow); a countersink's
    Diameter (its mouth) and Angle (an arrow down the bore wall at the foot of the cone, so dragging
    the foot deeper narrows the cone); a stepped hole's Step n diameter (at the step's mouth, on the
    rim diagonal at the level its wall starts, the sum of the depths above) and Step n depth (down
    the step's wall, opposite, `Measured::StepDiameter`, `StepDepth`, captions
    `hole_panel::step_diameter_caption` and `step_depth_caption`); a slot's Length (its tip) and
    Angle (a turn arrow at the other tip); a tapped hole's Thread depth (down the bore wall from
    where the bore starts, only with a thread length); and an up-to hole's Past the face, standing
    where its axis meets the face (an up-to-next hole's from the plane the recompute recorded,
    `ReachedEnd`). The countersink's are left out for a slot (which cannot be countersunk); dragging
    a counterbore, countersink or step value makes the size Custom as the diameter does, the thread
    depth and slot values keep it.
  - A hole sized by circles has all of these but the Diameter, standing on its first hole
    (`HoleTop`): the bore is that hole's circle (or the typed diameter when its centre has no
    circle), and with `CirclesAndHeads` every counterbore, countersink and step diameter and depth is
    drawn scaled by circle over typed diameter (`HoleTop::heads`, the `Mapping`'s scale), the way the
    recompute sizes it, while a drag sets the typed value the panel shows (position over scale).
  - An emboss's Depth (`Measured::EmbossDepth`, `Builder::emboss`), standing over the inside point of
    the first chosen region of its sketch (`SketchRegion::reference`) projected onto the first
    chosen flat face: raised, at the top of the material (the arrow along the face's outward
    normal); recessed, at the floor (along the inward normal, so a deeper drag cuts deeper). Left
    out for a wrapped emboss (faces of a cylinder or cone) and while no flat face is chosen.
  - A move face's Distance (`Measured::MoveDistance`), standing at the middle of the first chosen
    face (`face_stand`) along the Direction axis or the first flat chosen face's outward normal, and
    its Angle (`MoveAngle`), a turn arrow about the Tilt about axis standing at the middle of the
    first chosen face's first edge (`rim_stand`, apart from the distance arrow, which `clear_of`
    would otherwise drop), turning from that point at the face's distance from the axis or an arm of
    `ARROW_POINTS` if that is less (`Builder::swing_to`); the angle arrow is left out with no Tilt
    about axis. A draft's Draft angle (`DraftAngle`), a turn arrow about the hinge of its first
    chosen flat face (the line where the face meets the neutral plane, worked out as the kernel's
    `tilt` does) standing at the face's middle, its radial turned back by the face's current slope
    so the foot follows where the face's middle lands, and held to the kernel's steepest draft less
    a step; each face in `Own angle` also has its own turn arrow (`Measured::DraftFaceAngle(index)`,
    captioned `draft_panel::own_angle_caption`). Angle beyond has no arrow. An offset face's
    Distance; a datum plane's Offset and Angle (an arrow along the turn at an arm of `ARROW_POINTS`
    from the axis), and a `Datum::PointBy(Along)` or `Datum::PlaneThrough(SquareToCurve)`'s distance
    along an edge (`Measured::CurveDistance` on a `Track::Curve` from `displayed_station_track`); a
    `Thread` with `ThreadLength::Depth`'s depth (`Measured::ThreadedDepth`); and a `Scale`'s
    `Factor` (`Measured::ScaleFactor`, `Amount::Factor`, stepping by `FACTOR_STEP` along the body's
    arm from the scale centre).
  - A fillet's or chamfer's size (along the bisector of its faces into the material, foot on the
    rounded or cut face: `1/cos(a/2) - 1` or `sin(a/2)` of the size for faces turned by `a`, from the
    faces' normals at the edge's middle, which holds for convex and concave edges alike). A chamfer
    of two distances (First and Second distance) or of a distance and an angle stands each foot where
    the cut meets the face: the arrow of the first distance along the face the kernel measures it on
    (`caditor_kernel::measured_face`, so Measure from the other face moves it), the second distance's
    along the other face, and the angle's as a turn arrow about the first foot standing where the cut
    meets the other face (`Corner::cut_length`, the swing's radius being that point's distance from
    the first foot, or an arm of `ARROW_POINTS` when the cut misses). On a plane face a distance
    runs along the face's tangent line at the edge's middle; on a curved face it follows the face
    (`Corner::track_on`, `section_track`): a `Track::Curve` of the points on the face at
    `SECTION_SAMPLES` distances out to the body's diagonal (and the current one, so the foot is
    exact) measured straight from the edge point in the plane across the edge, each found by
    `chord_foot` projecting a guess onto the surface and back into that plane at that distance
    until the two agree; the angle's turn arrow
    then turns about the face's own line there (`Corner::back_from`) and its radius reaches where the
    cut first crosses a curved other face's track (`CurveTrack::first_crossing`).
  - A pipe's size, Wall thickness and Bend radius (`Measured::PipeSize`, `PipeWall`, `PipeBend`), on
    the start section's axis across the path (`stand.section.x_axis()`): the size from the middle to
    the outer rim (a round or square section's half, a triangle's third, where its right side meets
    that axis), the wall pointing inward from the outer rim (a triangle's wall slanting, so scaled by
    `2/sqrt(3)`), left out for a solid pipe; the bend radius at the middle of the first rounded
    corner (`bend_gauge`): between two lines along the bisector from the corner (`1/cos(turn/2) - 1`
    of the radius, as a fillet's size, `BendMiddles::AlongBisector`), and at a sharp corner touching
    an arc, spline or edge curve on a `Track::Curve` through the bend middles the kernel samples
    (`BendMiddles::Sampled`, the position being the radius), left out for a pipe without a sharp
    corner. A bend radius of zero stands at the corner and can be dragged out.
  - A coil's Diameter, Section, Pitch and Height (`Measured::CoilDiameter`, `CoilSection`,
    `CoilPitch`, `CoilHeight`), standing on the frame `Coil::frame` makes of the displayed axis
    (`displayed_axis`) and the wire's centre line at each angle (`Builder::coil`: radius from
    `Position`, plus the taper's slope): the diameter along the frame's x axis from the origin, at
    half speed; the section upward from the wire's top at a half turn (or the end of a shorter
    coil), at half speed; the pitch upward from the wire one turn up; the height upward from the
    wire at the coil's end. The pitch is left out when the coil is sized by height and turns, the
    height unless it is sized by it; like any arrow one pointing along the view is not shown, and
    the section's caption follows its shape (`coil_size_name`).
  - A helix's Diameter, Pitch and Height take the same `Measured` variants (`winding_mut` writes the
    helix's fields, the hover names a helix, `winding_noun`), standing on the kernel's `HelixSpec`
    made of the displayed axis (`Builder::helix`): the diameter from the axis along
    `HelixSpec::start_frame`'s x axis, so it follows the start angle, at half speed; the pitch
    upward from `HelixSpec::point_at` a turn past `body_start` (past the closed end and its change
    of pitch; a progressive pitch's arrow stands on the start pitch a turn on, its end a hair off
    the mean pitch of that turn), the height (`HelixSpec::height`) from its end, left out as a
    coil's. A flat spiral's arrows stand on `SpiralSpec` instead (`Builder::spiral` in
    `value_gauges.rs`): the inner diameter as the helix's, the pitch outward from where it starts,
    the outer diameter (`CoilHeight`, captioned and hovered as one, `is_flat_spiral`) from the axis
    through its end at half speed; its pitch and outer diameter never reverse it
    (`Measured::reversed`).
  - A rib's Thickness (`Measured::RibThickness`), standing on the first chain of the rib's sketch
    (`caditor_document::rib_stand`): for a rib parallel to its sketch on the first curve (a quarter
    of the way along) across the sketch, along or against its normal for One side and Other side,
    at half speed for Symmetric; for a web at the start of the chain along the way the curves are
    thickened (left of the walk from the first end for One side, right for Other side).
  - A shell's and a thin wall's Thickness; a shell's Own thickness of each face given one
    (`Measured::ShellFaceThickness(index)`, captioned `shell_panel::own_thickness_caption`),
    standing on the face (the middle of a flat face, `hole_tools::middle_of`; the middle of a curved
    face's first edge) along its outward normal, inward for Inside walls and outward for Outside and
    Both sides (half the thickness for the latter), left out for a face that matches several or
    none; an extrusion's Taper (shown with no taper too, zero clearing it; not along a direction)
    and an end Up to face's or Up to next's Past the face (an Up to next end stands on the first
    face's plane the recompute recorded, `ReachedEnd::level_over`; none when that face is slanted or
    curved).
  - A primitive's sizes (`primitive_arrows`, the mapping worked out from the footprint and anchor),
    including a wedge's Top length at the top of its slope and a prism's number of sides as a turn
    arrow on its second top corner (`PrismSides`, the corner's angle from the flat edge being half
    the angle one side subtends).
  - A linear pattern's Spacing (or Total length) per direction, at its last copy and only with two
    copies or more (a Count arrow on the same line read as a duplicate, so the count is typed); a
    circular pattern's Total angle and Count (halfway round to the original for a full turn) as turn
    arrows; a curve pattern's Spacing at its last copy when spaced by distance, and its Count at the
    second copy when spread evenly, on a `Track::Curve` of where `PatternPath::copy_at` places the
    copy at `CURVE_SAMPLES` reaches along the path and the current one, so the foot is exact and
    stays on the curve while dragged. A
    point pattern has no count or spacing: its copies are its sketch's points.
  Counts always step by one.
- A value arrow whose feature has a way to turn round is never held at one step when dragged back
  past zero: it flips instead (`Measured::reversed`, `ValueDrag::limited` keeping the sign of the
  drag), and the release writes the magnitude into the reversed kind, the readout adding
  `Measured::reversal_words`. A hole's blind Depth, a linear pattern's Spacing or Total length
  (that direction's `reversed`), a circular pattern's Total angle, a coil's or helix's Pitch and
  Height, and the height of a box, cylinder, cone, wedge or prism not centred on its place reverse;
  a rib's Thickness switches One side and Other side, a shell's and a thin wall's Inside and
  Outside. Symmetric, centred and Both sides values, a curve pattern (reversed walks from the other
  end of its path, so no drag runs through it) and every other value keep their least value.
- `Manipulator` holds them beside the primary handles as `Reach`, `Revolve`, `Place`'s and `Holes`'
  second part, or alone as `Manipulator::Value`, hit before the primary handles. Since value arrows
  stand at model positions while primary handles keep their size on screen, one coming within
  `CLEARANCE_POINTS` on screen of a primary handle's arrows or square, or of an earlier value arrow,
  is left out (`ValueHandles::clear_of`, `move_manipulator::segments_apart`) until zooming in parts
  them; its panel field stays and typing reaches it.
- While a handle is dragged (or its value typed) the open feature's panel is drawn from the draft's
  kind (`manipulator::publish_dragged`, `dragged`, read in `feature_tree::body`).
- Every handle drag snaps to the shown geometry under the pointer, ahead of the steps (Ctrl drags
  freely; `handle_snap.rs`): `Probe::snap` takes the CPU hits under the pointer
  (`Scene::hits_through`, `PickTable::within_reach`), keeps those no deeper than the nearest face that
  resolves (so the open feature's see-through preview, whose new faces the body before it lacks, hides
  nothing), and resolves them on the body as the feature sees it (its own body's state before it, a
  move's own body never): a corner first, then a round edge's centre or an edge's middle within
  `MIDDLE_REACH_POINTS`, then a face. What a face gives depends on the drag's `Guide`
  (`Manipulating::guide`): only a `Guide::Line` (a reach arrow, a move's arrow, a value arrow on a
  line) takes faces, a flat one by its plane and a curved one where the handle's line meets its surface
  (`meeting_curved`: `intersect_curve_surface` over the line across the body's box, hits outside the
  face dropped, the one nearest where the pointer's ray met the face kept; none is no snap). A line
  handle lands level with the point along its line, or on the face, only within `MAGNET_STEPS` steps
  of where the drag would be (`Snap::holds`), except that a point holds from anywhere once the
  pointer's ray passes more than `OFF_TRACK_STEPS` steps off the handle's line (`off_line`): dragged
  along an arrow over a body, the corners and hole rims under the pointer lie at other levels and
  would otherwise jerk the value away from the pointer; a plane handle (`Guide::Points`) lands on the
  point's projection, an arrow along one axis on that coordinate. A turning handle (`Guide::Points`)
  turns to the angle bringing the point into its turned plane, the half-plane through its axis and the
  dragged foot (`Swing::snapped_near`, taking the turn of that angle nearest where the drag would be):
  a revolve's arrow and a value arrow on a `Swing` (a datum plane's angle, a circular pattern's angle
  and count, a slot's or chamfer's angle, a prism's sides) put their foot's half-plane there, refused
  when the value it gives falls outside the drag's range or `Measured::accepts` would change it (so a
  count snaps only where a whole count lands); a move's ring turns by the angle from the spot grabbed
  to the point about the ring's axis (`MoveDrag::turned_to`). A value arrow on a curve
  (`Guide::Points`) takes the track position nearest the point, kept only when the track passes
  within `MAGNET_STEPS` steps of it and the value lies that near where the drag would be
  (`Snap::holds_on_track`). The value set is measured, never a
  reference, and the readout ends with what it snapped to ("to a corner").
  - `handle_snap.rs` also resolves `Pickable::Origin` (`SnapKind::Origin`), `Pickable::Plane`,
    `Pickable::FramePlane` and datum planes (`SnapKind::Plane`, line guides only), datum points and
    frames (`SnapKind::Point`), and visible sketch `Entity::Point`s (`SnapKind::Point`).
- Typing a digit while a handle is hovered or held (outside a sketch) opens the typed-point field
  (`app-input.md`) labelled with that handle's field (`Manipulator::typing`, `manipulator::Typing`; a
  square takes "x, y"), dropping a drag in progress; the text previews as typed and Enter commits the
  expression as typed, parameters included, into the slot a drag writes (`Typing::transaction`, through
  `field::checked`). Each value is held to the `feature_fields::Rule` its panel field holds
  (`Typing::parse`, rules from `Measured::rule`, `Reach::field_rule` and `turn_handles::field_rule`,
  none for positions and moves), except that any `Measured` whose `reversed` is `Some` accepts
  negative typed values (`Rule::FlipWhenNegative` / `Rule::FlipTurnWhenNegative`) and flips the
  feature via `value_handles::written` + `reversing::unsigned`, matching dragging past zero. A refusal
  stays in the field in the panel's words, Escape drops the preview. A driven value opens no field.
- With no handle hovered or held and no drag running, the same typing reaches the open feature's
  main value (`manipulator::primary_typing`), chosen from the feature's kind and never from the
  arrows the view happens to show, so looking along an extrusion still sets its distance: an
  extrusion's first distance (`reach_handles::primary`, falling back to `value_handles::primary` for
  `EndOffset`, `WallThickness` or `Taper` on `ThroughAll`/`UpTo*`), a revolve's first angle
  (`turn_handles::primary`, falling back to `WallThickness`), else `value_gauges::primary`, an
  exhaustive match a new kind must answer (a hole's diameter, or depth when sized by circles; a
  fillet's or chamfer's size; a shell's thickness; an offset or moved face's distance; a draft's angle
  or `DraftFaceAngle(0)` when only own-angle faces exist; an emboss's depth; a thread's depth; a
  scale's factor; a primitive's first size; a pipe's size; a coil's or helix's diameter; a rib's
  thickness; a datum plane's offset, angle or curve distance; a linear pattern's first spacing, a
  circular one's count, a curve one's spacing or count). Every other kind and a driven value take no
  typing, and the prompt then names no field (`app-input.md`).

## Thread

- Thread (Alt+Shift+O) takes the one selected cylindrical face of a shown body
  (`thread_tools::selected_face`; a flat face, several faces or anything else selected with it is
  refused in words; with nothing selected it waits for the face clicked next, see Fillets, chamfers
  and shells) and creates a `Thread` named "Thread on <the face in words>" (numbered when taken),
  of the ISO metric coarse size nearest the face (minor diameter for a bore, major for a shaft), the
  side's first class, right-handed, the whole face long and `ThreadForm::Modelled`, then opens it.
- Form (Modelled, Cosmetic, `thread_panel::form_rows`, a segmented row: one undoable change per
  click, keyboard reachable like every segmented row) sits under the face; a taper pipe thread shows
  `DRAWN_ONLY` instead. While modelled threads are shown as cosmetic, a modelled thread's panel (and
  a modelled tapped hole's) says so (`thread_panel::SHOWN_COSMETIC`).
- The panel reads face and side from the body as the thread sees it (`thread_tools::threaded_bore`).
  Switching Standard takes the standard's size nearest the face and its first class for the side; Class
  is hidden when the side has only one. The Face row takes another face with Use selected or Choose in
  the view (`Slot::ThreadFace`, `thread_tools::face_change`): the one round face `selected_face`
  accepts, existing where the thread sits, keeping the size while it fits the new face (else the
  standard's nearest) and the class while the side offers it.
- Show modelled threads as cosmetic (`Command::ToggleCosmeticThreads`, View menu and palette, a
  toggle shown On/Off through `ToggleStates::cosmetic_threads`; invoked in `status_bar`) is session
  state on `Model` (`threads_shown_cosmetic`), not content: while on, `Model::recompute` and draft
  previews submit `Document::threads_as_cosmetic` (`Model::as_shown`), so the evaluation shown has
  every modelled thread evaluated as cosmetic, and switching back reuses the cached cuts. Toggling
  resubmits an open draft and says what changed (`THREADS_COSMETIC_ON`, `THREADS_COSMETIC_OFF`).
- Only cosmetic threads are drawn (`PlacedThread::modelled` is skipped: the cut shows itself).
  They are drawn on shown bodies (`scene::Builder::threads`, from `placed_threads`), outside sketch
  editing: the thread's circle (major diameter for a bore, minor for a shaft) solid at its start, the
  same circle dashed at its end and four dashed lines along it, each `Stroke::DashedWhereHidden`, in
  `ScenePalette::thread` (3:1 on a body in high contrast), the open thread in the selected colour and
  wider. A hidden thread is drawn only while open. A tapped hole's threads are drawn the same way, and
  the Hole panel says so.

## Combine

- Combine (Alt+J) creates a Join at once when the selection touches faces, edges or vertices of two
  or more shown bodies, or two or more bodies are chosen in the tree. Picked in the view, the first
  picked is the target and the rest are the tools (`Selection::in_pick_order` through
  `body_selection::bodies_in`); in the tree, the earliest body is the target and the rest are tools.
  With one body named (it becomes the target) or none, while two shown bodies stand
  (`combine_tools::choosable`), it enters choosing instead (`EditingCommand::ChooseCombined`,
  `SketchEditing::combining`), since a plain click replaces the selection and two bodies are hard to
  select: the view prompts for the target, then for the body to combine into it; a click on a body
  (`EditingCommand::CombineWith`) sets the target, and on a second body creates the Join, a click on
  the target again unsets it. The chosen target is kept while it stands in the evaluation
  (`Document::bodies_standing_in`, so a separate piece, whose id only the evaluation knows, stays
  chosen; `SketchEditing::sync`). A card at the end of the tree, scrolled into view when it appears
  (`combine_panel::show_choosing`, `feature_tree::combining_card`) lists the target and tool bodies
  to choose from the keyboard, with Cancel; Esc, Cancel or the lit Combine button stops; opening a
  sketch or feature ends it. Box selection, the view's menu and sketch region picks are off
  meanwhile. Fewer than two shown bodies refuse in words (`CombineError::NeedTwo`, `NoOtherBody`).
  The created Join opens the panel: Operation (Join, Cut, Intersect), Target and Tool lists
  (`Document::bodies_before`, each leaving out bodies the other rows hold), Swap target and tool
  (`combine_panel::SWAP`, `swapped`) in one edit, Also with further tool bodies, and Keep tool.
  Nothing is chosen in the view while it is open.

## Move

- Move body (Alt+M, M) takes every body whose faces, edges or vertices are selected or chosen in the
  tree (`move_tools::selected_bodies`, `MoveSource`) and creates one `Move` of them all (the first
  its `body` and the rest `more_bodies`) of zero turns and distances, then opens it. With nothing
  naming a body (no selection of one, no tree row), Move, Copy, Scale and Split body take the only
  body standing and shown (`move_tools::chosen_or_only_body`, `body_selection::standing_bodies`):
  with several they ask for one as before, with none they say to make or show one
  (`body_selection::NO_BODY_SHOWN`). With one reference image selected and nothing else, or its
  tree row alone chosen (`move_tools::chosen_image`, `Offers::moved_image`), Move opens that image
  instead (`MoveStart::Image`), its handles being how a picture moves (Reference images, below);
  its hover names the image. Copy body (Alt+Shift+C, also a body's right-click menu) does
  the same with `copy` set, named Copy N. The panel's Result row (`move_panel::RESULT`, Move body
  or New body, the same `feature_fields::segmented_row` as a mirror's) switches `copy`, one "Edit
  <move>" change, a copy others use refused in a notice (`BodyInUse`). Its Bodies rows
  (`move_panel::BODIES`) list each body with Stop moving this body (`move_tools::without_body`, the
  last one disabled), Use selected (`added_bodies`) and Choose in the view on `Slot::MoveBodies`
  (a click toggles a body in or out until Escape, lighting hovered bodies whole as Mirror's body
  slot does); a body made at or after the move or a copy of its own is refused. New moves turn about
  the centre of their bodies' box; Turn about (Centre, Origin, Axis) changes it. Fields are
  expressions (key `move-field`, `offset` or `turn`, axis index). Switching to Axis
  (`move_tools::about_axis`) takes the one axis the selection names, else Z when it names none,
  keeping any angle set, and refuses a selection naming several or a later one in a notice as
  `axis_change` does (`first_axis`);
  its Axis row is a combo of principal and earlier datum axes with Use selected and Choose in the
  view (slot `MoveAxis`, the palette's Turn moved body about selected axis,
  `move_tools::axis_change`), followed by Angle (key `angle`); the turns about X, Y and Z are then
  shown only while not zero. Nothing else is chosen in the view while it is open.
- While a move is open (nothing being chosen) a manipulator stands at the centre of the moved body's
  box, following its preview (`move_manipulator.rs`): an arrow along each world axis in the axis colours
  (`selection::Axis::colour` from the palette's `axes`) and a square per plane, on the front layer in the overlay batch at a constant
  size in points (`ARROW_POINTS`); an arrow pointing at the eye or a square seen edge-on is left out.
  "At the eye" is judged against the ray from the eye to the arrow (`View::sight_at`, the camera's
  forward in orthographic), as every arrow's gate does (the reach and value arrows too), so an
  off-centre arrow in perspective never gets a drag that amplifies the pointer.
  Hit-testing is on the UI thread in screen space (`MoveHandles::hit`, arrows within `HIT_POINTS`
  winning over squares), needing no pick; the hovered or dragged handle turns
  `ScenePalette::handle_highlighted`, the hover says what a drag does, and a click on a handle selects
  nothing.
- A primary drag on a handle (`PrimaryDrag::Manipulate`, `Manipulating`) follows the point of its axis
  nearest the pointer's ray (`Ray::closest_along_line`) or where the ray meets its plane, from where it
  was grabbed, in steps of 1, 2 or 5 of a power of ten about `STEP_POINTS` on screen (Ctrl free). Each
  change is an `Action::Preview` with a readout of the distances beside the pointer; release commits
  one edit setting the dragged distances to measured values (a named one through its parameter), Escape
  or leaving the feature drops it.
- A move turning about its body's centre stands its manipulator at that centre (as moved) and adds a
  ring about each axis (`Handle::Turn`, `RING_REACH` beyond the arrows, left out when edge-on). A drag
  turns the body by the angle swept round the centre in the ring's plane, in steps of
  `TURN_STEP_DEGREES` (Ctrl free) or onto a point under the pointer (Value handles below), previewed
  and committed like an arrow: a turn about an axis applied
  after the others (Z, or Y with no Z turn, or X alone) adds to its own field, any other is composed
  with the turns there and written back as three turns (`turns_about_axes`), changing only fields whose
  value changed. A move turning about the origin has no rings. A move turning about an axis stands its
  manipulator on that axis, at the foot of the body's centre moved by the whole placement
  (`Move::placement`: the turns about X, Y and Z kept from another centre turn it about the axis's
  origin, then the distances shift it), with one ring (`Handle::TurnAbout`, `ScenePalette::handle`),
  its axis turned the same way, whose drag adds the swept angle to the Angle field the
  same way.

## Mirror, split, mate and scale

- Mirror body (Alt+Shift+M) takes every body of the selection or chosen in the tree
  (`move_tools::chosen_bodies_beside`) and creates one `Mirror` of them all, the first its `body`
  and the rest `more_bodies` (`MirrorSource::also`), each image a new body
  (`mirror_tools::NEW_MIRROR_OUTCOME`, `MirrorOutcome::NewBody`, as Copy body makes one, leaving the
  originals as they are), across the one principal or datum plane selected with it, else the one
  selected flat face (of that body or another), else the YZ plane (`datum_tools::chosen_plane`); a
  selected datum axis or point, a datum after the bar or several planes are refused. With nothing
  naming a body (no body pick, no tree body, no face taken as the plane) it never picks one itself:
  `mirror_tools::source` answers `MirrorStart::ChooseBodies` and the command enters choosing
  (`EditingCommand::AwaitFirstPick(FirstPick::MirroredBodies)`,
  `SketchEditing::is_choosing_mirrored`, prompt `CHOOSE_BODIES_PROMPT`, Escape `CancelFirstPick`),
  refused when no body stands; a click on a body (`viewport::pick_action`,
  `mirror_tools::chosen_body_actions`) creates the mirror of it across a plane selected beforehand,
  opens it and goes on choosing on `Slot::MirrorBodies`. While bodies are chosen (this, Combine's
  choosing, or `Slot::MirrorBodies`) the hovered body lights whole (`viewport::whole_body_hovered`),
  and an open whole-body mirror lights the bodies it mirrors as chosen rows do
  (`viewport::mirrored_bodies`). The panel chooses a principal, datum or coordinate system plane
  from a combo, or any earlier plane or flat face with Use selected, Choose in the view (slot
  `MirrorPlane`) or the palette's Mirror across selected. Its Result row (`mirror_panel::RESULT`, a
  `feature_fields::segmented_row`) chooses New body, Add to body (each joined to its original) or
  Replace body (each image in its original's place), each one "Edit <mirror>" change; leaving New
  body while a later feature uses an image is refused in a notice (`BodyInUse`). Its Bodies rows
  (`mirror_panel::BODIES`, whole-body mirrors only; otherwise a plain Body row) list each body with
  Stop mirroring this body (`mirror_tools::without_body`, the last one disabled), Use selected
  (`added_bodies`) and Choose in the view on `Slot::MirrorBodies`, which keeps choosing: a click on
  a body adds it or leaves it out (`toggled_body`), a click on a plane makes it the mirror's plane
  (`chosen_body_or_plane`); a body made at or after the mirror (`LaterBody`) or one of its own
  images (`OwnImage`) is refused in words.
- The principal planes show while bodies are chosen for a mirror (`is_choosing_mirrored`,
  `Slot::MirrorBodies` wanting planes) and while a whole-body mirror is open
  (`visibility::used_principal`), so its plane can be clicked: while choosing the first body a
  click on a plane (`mirror_tools::names_a_plane`, any principal, datum or coordinate system plane
  `chosen_plane` takes, no face) selects it as any click does and the body click mirrors across it;
  on an open whole-body mirror with nothing being chosen it sets the plane
  (`mirror_tools::plane_click`, through `plane_change`, the same plane again doing nothing).
- With rows chosen in the tree that a pattern would repeat (`pattern_tools::repeatable`), Mirror body
  mirrors those features instead (`MirrorSource::mirrored`), named "Mirror features N"; its Mirrors rows
  list them and Mirror the chosen features takes the rows chosen now; it adds to the body
  (`MirrorOutcome::AddToBody`) and Result is hidden. The
  open mirror shows its body and reflected cuts like a pattern of holes.
- Mirror faces (`Command::MirrorFaces`, Bodies group) takes the selected faces of one body
  (`mirror_tools::faces_source`) and, from the rest of the selection, a principal, datum or coordinate
  system plane, else the YZ plane, and creates "Mirror faces N" mirroring the region they bound, then
  opens it. Its panel lists the faces in words (`offset_face_panel::face_row`, read on the body as the
  mirror finds it, `body_result_seen_by`), each with Stop mirroring this face (the last leaves the whole
  body mirrored); Mirror the selected faces (also `Command::MirrorSelectedFaces` on the open feature or
  the tree's row) takes the faces selected in the view now (`mirror_tools::faces_change`), as Mirror the
  chosen features takes tree rows, each clearing the other. Result shows only while the whole
  body is mirrored.
- Split body (Alt+K, also a body's right-click menu) takes the body the same way and creates a
  `Split` along what is selected (`split_tools::source`, `source_for` from the Bodies group): a
  plane or flat face chosen as Mirror's is, else curves or regions of one earlier sketch, else
  exactly one selected curved face (`chosen_surface`, through `sketch_placement::surface_at`) as a
  `SplitAlong::Surface` with the body beside it split, else, with faces or edges of exactly two
  bodies and no tree rows, the first picked is split along the second; nothing chosen leaves it
  `SplitAlong::Unchosen`, waiting, opened choosing on `Slot::SplitPlane`, which choosing from the
  Split along list stops. Split along lists principal planes, every other body standing before the
  split and every earlier sketch that is one open chain (`is_open_chain`), worded by
  `split_tools::describe`; Use selected, Choose in the view (slot `SplitPlane`) and the palette's
  Split along selected take a plane or flat face, a sketch curve, one curved face, or an edge of
  another earlier body (`along_change`); Split face takes the same through `chosen_along`. While
  open both bodies show as previews.
- Mate body takes picks in pick order (`mate_tools::source`), resolved at the bar. Of two picks the
  first naming a body is the one moved (it must be shown), so a fixed plane or axis may come first;
  two picks of one body are refused (`MateError::SameBody`). Two picks make, tried in this order: a
  faces mate (a flat face of the body, then a flat face of another body or a plane,
  `datum_tools::plane_reference`); an axes mate (an axis of the body, a straight edge or round face,
  then any axis, `axis_reference`); a tangent mate (a cylindrical or spherical face of the body,
  `moving_round`, then a plane); a flat face resting on a round one (flat face of the body, then a
  cylindrical or spherical face of another body, `round_target`); a point mate (a corner, round edge
  or sphere of the body, then a point, `point_reference`, or else a plane). Four picks, two on the
  body (a flat face and an axis) and two off it (a plane and an axis), in any order within each
  pair, make a flush and concentric mate. Mate body at an angle takes the same two flat faces or
  axes and makes an angle mate at 90 deg (`angle_source`). Either creates "Mate N" (faces flush at
  distance 0) and opens it. A mate keeps the kind it was made with.
- The mate panel (`mate_panel.rs`) names each reference with Use selected and Choose in the view (slots
  `MateMoving(MatePart)`, taking only the moving body's references, and `MateTarget(MatePart)`, only
  references off it; `MatePart::Axis` is the axis pair of a flush and concentric mate); an angle mate's
  Angle runs 0 to 180 deg.
- Scale body (Alt+Shift+S) takes the body the same way and creates a `Scale` by 1 about the middle
  of the body's bounding box (or the origin if unmeshed), focusing its Factor field on open
  (`scale_panel::factor_field_id`). The factor is a plain number above zero; Centre in (World, or a
  coordinate system above it, through `feature_fields::frame_row`, shown once the model has one)
  measures the centre from that origin along its axes; fields are expressions (key `scale-field`,
  `("factor", 0)` or `("center", axis index)`).
  Centre at: Use selected or Choose in the view (`Slot::ScaleCentre`, `scale_tools::centre_change`)
  writes the coordinates of the one selected point (`datum_tools::point_reference`: a corner, round edge
  or sphere centre placed on its body as it stands before the scale, `PointReference::on_body`, else a
  sketch or datum point or the origin as shown, `measure::point_of`), and Body centre
  (`scale_panel::BODY_CENTRE`, `body_centre_change`) the middle of the body's box before the scale; both
  as measured values in the Centre in system.

## Scale model

- Scale model… (`Command::ScaleModel`, Bodies group, no default key, refused while a sketch is edited)
  opens a modal (`Workspace::scale_model`, dropped with the session) with the Factor (an expression
  giving a plain number; Enter scales), the Centre (the origin, a datum point or a coordinate system's
  origin, read from the evaluation) and what to Scale (Typed values, or Values and parameters,
  `ScaledValues`). It builds `Document::scaled_in` with the evaluation (`scale_model::scaling`; the
  evaluation gives a datum or face section's frame, `drawings.md`) and applies it as one undoable
  change with a notice summing up what changed, what was left to follow parameters, which holes lost
  their standard size and which threads to check; a refusal (no factor, a length, zero or less, 1)
  stays in the dialog as an error callout. While the centre is off principal geometry some features
  use, an info callout (`moving_words`, from `displaced_by_scale` cached per revision and centre) names
  each feature and geometry before anything is applied, and the notice says which datums they now use.
  The transaction also rewrites the length cells of the inactive configuration rows with the same
  rescaler as the parameters they set, in one `SetConfigurations` (the active row follows the live
  values).

## Configurations

- Configurations… (`Command::Configurations`, Bodies group, no default key) opens a modal
  (`Workspace::configurations`, dropped with the session) holding the model's configurations
  (`document.md`) as a table: a row per configuration (switch, Rename, Duplicate, Delete; a click on
  its name switches to it, a double-click renames it), a column per
  configured value still in the model (named by `value_name`: the parameter, "<feature> suppressed",
  "<body> colour"). A parameter's cell is a `commit_field` taking an expression; a suppression a
  checkbox; a colour a combo of the default colour, Custom colour… and the body colour swatches.
  Custom colour… opens `colour_selector.rs` (`configurations::colour_selector_id`) in a card under
  the table for that row and value (`ConfigurationsDraft::custom_colour`), each settled colour one
  change, until Done. Editing a cell of the active row edits the
  model itself. Add configuration copies the live values (the first becomes active); Configure a value
  is disabled with `NOTHING_TO_CONFIGURE` on hover when every value is configured. Every change is
  one undoable transaction checked first; a refusal stays in the dialog as an error callout. The dialog returns every outcome of a frame (a cell
  committing as Close is clicked applies, then closes), never one of them.
- A configured column and any expression in a row's cell count as uses of a parameter
  (`Document::used_parameters`, `parameter_users`, naming "<row> configuration" or "the
  configurations"), so Delete on it is `inline_parameter`: the other rows' cells get its value (the
  row's own cell when it is the column) and its column and cells go, in one `SetConfigurations` before
  the removal; `Edit::RemoveParameter` refuses one the configurations still name, and `transaction_to`
  empties the table first.
- The palette lists each configuration as "Switch to <name>" (`Choice::Configuration`,
  `Palette::take_configuration`), the active one unavailable; Enter applies
  `configurations::switching`.

## Patterns

- With rows chosen in the tree that are all extrusions, revolves, holes, primitives, fillets,
  chamfers or shells on one body (`repeatable_on`) and not only fillets, chamfers and shells
  (`pattern_tools::repeatable`, from the tree's raw rows, which the offers carry beside its bodies;
  blends and shells alone have nothing to follow, so they repeat the body), Linear and Circular
  pattern repeat those features instead of the body, with a
  default spacing of twice their tools' extent along the direction. The Repeats rows list them (the
  last Stop repeating leaves the whole body repeated), and Repeat the chosen features takes the rows
  chosen now (Ctrl+click while the pattern is open).
- Otherwise Linear and Circular pattern take the body of the selected faces, edges or vertices or of the
  tree (`move_tools::chosen_body`), the last body standing only with nothing selected, and the one
  selected axis, straight edge, round face or sketch line as direction or axis (edges and faces of the
  body itself count only when nothing else is selected), else for a linear pattern the X axis
  (`pattern_tools::source`). A circular pattern never takes an axis it was not given: with none
  selected it opens with no axis and the Axis slot waiting for a click in the view
  (`Slot::PatternDirection`, as a sweep waits for its path), waiting (not failing) until one is chosen;
  switching another kind to Circular keeps a linear pattern's first direction and otherwise leaves
  the axis unchosen. While open the patterned body is shown with its directions or axis drawn
  like a revolve's axis. Direction, Second direction (also None) and Axis are `axis_row`s listing the
  principal axes and datum axes made before the pattern (`pattern_tools::listed_axes`, set through
  `with_axis`), an unset one reading None chosen.
- Each linear direction has a Measured switch (Each, Overall), captioned Spacing or Total length.
  Switching keeps the copies in place when the count is a plain number (`pattern_panel::respaced`: a
  literal multiplied, or divided where the quotient is exact in decimal (`5 mm` over 2 is `2.5 mm`,
  `10 mm` over 3 stays `10 mm / 3`), else the expression times or over the steps, and switching back
  undoes a times or over of the same steps, so `10 mm` returns as `10 mm`), otherwise it keeps the
  expression.
- Instances is a grid of `widgets::instance_toggle`s, one per instance at its step along each
  direction, checked when made; clicking one leaves it out or brings it back as one undoable change, the
  original disabled. The grid is laid out like the copies in a view along the pattern's directions
  taken as +X and +Y on screen (the top and front views): columns run left to right with the first
  direction, rows run bottom to top with the second, so the original is at the bottom left; a reversed
  direction (`Pattern::reversed_directions`) flips its axis, keeping the original on the side it sits
  relative to its copies. The grid does not follow the camera, so it is not re-laid while orbiting.
  Rows are built from the top down (`grid_order`), which is also the keyboard order. Switching between
  linear and circular clears the left-out instances. Where the columns times the rows pass
  `MAX_PATTERN_INSTANCES` the grid is not drawn (up to 100 by 100 toggles with names and hovers each
  frame) and a `Tone::Warning` callout says how many copies the pattern makes and to lower the counts
  instead.
- Curve pattern and Point pattern (`Command::CurvePattern`, `PointPattern`; Model › Patterns) take the
  body as Linear and Circular do, except that a selection of sketch geometry alone, like an empty one,
  leaves the body to the last one standing (anything else naming no body, such as an axis, plane or
  centre of mass, is refused), plus a sketch (`sketch_pattern_tools::source`): the one whose curves,
  points or regions are selected (several sketches, one made after the bar, or one that does not fit
  are refused in words), else the last sketch above the bar that no later feature uses and that fits
  (`guess`): its curves one chain (`is_curve_path`) for a curve pattern, at least one lone point for a
  point pattern. A curve pattern with model edges selected follows them instead of a sketch
  (`sketch_pattern_tools::selected_edge_path`, edges of one body captured in its shown state, else
  refused in words; `PatternSource::edges`), the body being the edges' unless chosen in the tree. A
  curve pattern starts with 4 copies spread evenly, kept as they are (`sketch_pattern_tools::curve`);
  a point pattern moves its copies from the origin.
- The Shape switch has all four kinds (Linear, Circular, Curve, Points). Switching to Curve or
  Points keeps the pattern's sketch when it fits, else guesses one, else is refused saying what to
  draw (`pattern_tools::reshaped`); a count carries over between Linear, Circular and Curve, and the
  whole reshaped pattern is applied, so left-out copies of the old shape are dropped. A curve
  pattern's Curve row lists fitting sketches above it (`sketch_pattern_tools::listed`,
  `Slot::PatternPath`), reading "None, it follows edges" while it follows edges, and its Edges row
  (`pattern_panel::edges_row`, `edges_words`) counts the edges and their body and takes edges by
  `Slot::PatternEdges`, which keeps choosing: a click adds an edge of the path's body or takes it
  out again (`sketch_pattern_tools::toggled_edges`, resolved in the body as the pattern sees it), an
  edge of another body starts a new path, and the copies left out are cleared. A curve pattern
  waiting for its edges opens that slot from the tree; a point pattern's Base point takes a point as
  a datum point does (`Slot::PatternBase`) and, as its copies are named by point, it has no instance
  grid but a line counting the copies left out with Bring the copies back. Reverse the direction
  refuses a point pattern in words.
- Result (`pattern_panel::RESULT`, a `feature_fields::segmented_row` before Body, hidden while the
  pattern repeats features) chooses Add to body or New bodies (`PatternOutcome`), each one "Edit
  <pattern>" change; leaving New bodies while a later feature uses a copy is refused in a notice
  (`BodyInUse`).
- While a pattern is open, a click on a face of one of its copies (`FaceOrigin::Copy` of this pattern,
  found through the shown body's result, the patterned body or one of the pattern's own copy
  bodies, `pattern_tools::clicked_copy`) leaves that copy out as the
  grid would, and hovering says so; other clicks select as usual. A copy left out is no longer drawn, so
  the grid or Undo brings it back.

## Visibility

- Sketches, datums and body-making features can be hidden (a body through its feature); hidden ones are
  not drawn, picked, kept selected or counted in fitting, except the edited sketch and open datum.
  Extrude and Revolve hide their sketch in the same transaction. Every hide control is also a command.
  Hide selection and Hide everything but the selection take the rows chosen in the tree as well as the
  view's selection (`visibility::hideable_rows`: a row that can be hidden stands for itself, any other
  for the body it changes), and Hide or show feature toggles every chosen row, else the open feature
  (`toggle_rows`: hides all while any is shown). Hide everything but the selection
  (`visibility::hide_others`) hides in one transaction every other shown hideable feature and principal
  item, except the edited sketch; a kept piece (`document.md`, Separate pieces) keeps its feature shown
  and hides the feature's other shown pieces (`Evaluation::pieces_made_by`) unless the feature itself
  is kept, and names the transaction by the piece's body name. `visibility::is_shown` reads any body
  ID through `Document::body_hidden`, so a shown piece's faces, edges and vertices stay selectable.
- Hide or show every sketch, datum or body (`Command::ToggleSketches`, `ToggleDatums`, `ToggleBodies`,
  View menu; `visibility::toggle_kind`) is one transaction per kind: while any of that kind is shown it
  hides every one shown, otherwise shows them all; the edited sketch is never touched, and a model with
  none of the kind refuses in words. Body-making features count as bodies, as `can_hide` judges them.
- Principal planes, axes and origin hide through a group row (`principal_tree.rs`) with an eye for the
  group and one per item. Each item is set in the document (`document.md`) to show when needed
  (`PrincipalShowing::WhenNeeded`, the default), `Shown` or `Hidden`; `visibility::PrincipalView`
  decides what is drawn now, and the scene, availability (`Pickable::is_available`) and the tree
  all read it (`PrincipalView::shows`), so what is drawn is what is picked:
  - `Shown` is always drawn (outside sketch editing, where only the edited sketch's references
    and what Project or Intersect offers show).
  - `WhenNeeded` is drawn unless the model tucks it away: Show principal planes only when needed
    (`ViewDetails::principal_when_needed`, on by default; `Command::ShowPrincipalWhenNeeded`, a
    View menu and palette toggle) is on and a shown body stands at the bar
    (`visibility::has_shown_body`: hiding every body brings it back). Tucked geometry is still drawn
    while a tool needs its kind, while selected, or while its tree row is hovered
    (`PrincipalView::previewed`, from `visibility::previewed_principal`), so a row click selects it
    and shows it.
  - `Hidden` is drawn only while a tool asks to click its kind (`PrincipalView::chosen`), never for
    a tool merely using it.
- Needs are per kind (`PrincipalSet`: `PLANES`, `AXES`, `ORIGIN`), so a tool brings back only what
  it can take. Chosen (`visibility::chosen_principal`): New sketch choosing its plane, bodies chosen
  for a mirror and the sketch Intersect tool take planes, the Project tool axes and origin, and a slot
  chosen in the view what `Slot::principal_wanted` answers (an exhaustive match each new slot must
  answer: a revolve, pattern, move or coil axis takes axes, a mirror, split, draft or primitive
  place takes planes, a pattern base, scale centre or loft end the origin, a datum's references and
  a mate's target all). Used (`visibility::used_principal`): Measure open and an open datum or
  coordinate system take everything, an open whole-body mirror planes, an open plane list planes
  and an axis list axes (`feature_fields::principal_combo` publishes its kind through egui temp
  data, read next frame by `visibility::take_listing`).
- `app::perform` ends by working out the view (`visibility::principal_view`) into
  `Model::set_principal_view`, which reaches the scene and availability through
  `Context::principal` and the tree directly. Nothing of it is journaled, undone or marked unsaved.
- The explicit controls are content changes, undoable and saved with the model, and act on what the
  tree reads as shown (`PrincipalView::reads_shown`: drawn and not `Hidden`). Showing (an eye, the
  group eye, Hide or show principal planes, Show everything for hidden ones) sets `Shown`; hiding
  (an eye, the group eye, P, Hide selection, Hide everything but the selection) sets `Hidden`.
  Let principal planes, axes and origin show only when needed (`Command::PrincipalOnlyWhenNeeded`,
  View menu, palette, the group's and rows' right-click menu `principal_tree::ONLY_WHEN_NEEDED`;
  `visibility::principal_only_when_needed`) sets every item back to `WhenNeeded` in one change,
  refused in words when all already are. A tucked row's eye says Show, and keep shown
  (`principal_tree::eye_hover`), a hidden one's Show.
- What is drawn fades in and out over `FADE_SECONDS` (`visibility::PrincipalFade`, owned by the
  viewport, advanced with the camera and scaled by its transition scale, so Reduce motion and no
  transitions make it instant): `PrincipalView::fading` carries the steps left (`FADE_STEPS`, so the
  scene key changes a dozen times per fade, not every frame) and `PrincipalView::opacity` the alpha
  the scene multiplies in (`scene::PrincipalPresence`). Geometry fading out is drawn but never
  picked; geometry fading in is picked at once. The viewport counts as animating while one runs.
- A principal plane fades as the view turns it edge-on (`visibility::EdgeOn`, worked out by the
  viewport from the sight to the origin, `View::sight_at`, so in perspective a plane is edge-on
  when the eye lies in it): fully drawn from `EDGE_ON_FADED_DEGREES` off edge-on, neither drawn
  nor picked within `EDGE_ON_HIDDEN_DEGREES`, in `EDGE_ON_STEPS` so orbiting rebuilds the scene
  only inside that band. In a standard view the two planes seen as lines no longer cover the axes
  or catch clicks meant for them. A selected or hovered plane is drawn and picked whatever the
  angle, and Intersect draws the planes crossing the sketch regardless, since they are seen
  edge-on from it. Availability ignores the angle, so turning the view never drops a selection.

## Datums

- Points are taken from the selection by `datum_tools::point_reference`: the origin, a datum point, a
  corner, the centre of a round edge, the centre of a spherical or toroidal face or a sketch point made
  before the datum; a sketch line is an axis (`axis_reference`).
- Plane starts from the selected plane or flat face (XY otherwise), turned about the selected axis,
  straight edge or round face if any, else offset; three points make a plane through them, two
  planes one midway, an axis and a point one through both. Axis runs along the selected axis,
  straight edge, round face or sketch line, where two selected planes or flat faces meet, through
  two points, or square to a plane through a point. Point (Alt+Shift+P) sits at the one selected
  point, else the origin, with zero offsets. The XY plane and origin are the start only for an empty
  selection; a non-empty one holding nothing usable (a sketch region or constraint, a centre of
  mass, a body item) is refused with `DatumFromSelectionError::PlaneChoices`, `AxisChoices` or
  `PointChoices`. A selected face, edge or corner giving nothing (curved, made later, not
  recomputed) refuses with that reason.
- Selections giving the constructed forms (`document.md`): Plane with two axes or straight edges passes
  through both, and with one non-straight edge and nothing else stands square to it at 0 mm along
  (`PlaneThrough::SquareToCurve`); Point with two axes or straight edges sits where they cross, with an
  axis and a plane where they meet, with three planes where they meet, with one edge that is not round
  at 0 mm along it (`PointBy::Along`), with one sphere or torus face at its centre, with any other one
  face at its centre (`PointBy::FaceCentre`), with two points, corners or round edges midway between
  them (`PointBy::Midway`, "Midway between the centres of two round edges of …", the midpoint
  Measure marks). A curved face and a point giving no other form
  (`datum_tools::face_tangent`: for Plane a curved face giving no axis, such as a sphere, spline or
  extruded face; for Axis any curved face but a sphere) make Plane touch the face nearest the point
  (`PlaneThrough::TangentAt`) and Axis stand square to it there (`DatumAxis::SquareToFace`).
  Combinations keeping an older meaning (an axis and a plane turn a plane; one round edge is a centre; a
  round face and a point are a plane through its axis; a sphere and a point an axis through both) keep
  it.
- A plane through references, a point and the new axis forms show a Defined by (or At) row re-chosen
  from the selection, refused while nothing is selected. A plane through an axis and a point switches
  between Contains it and Square to it, and for a round face's axis also Tangent to it
  (`PlaneThrough::Tangent` for a cylinder or cone, the point picking the side, else `TangentAt`), going
  back keeping the face and point; a point at an edge switches between Its centre (round edge), Along it
  and Its middle (`PointBy::EdgeMiddle`). Choosing again from the selection keeps the form a panel was
  switched to and its distance (`keeping_plane_mode`, `keeping_point_mode`). Choosing in the view holds
  up to two clicks (`Picking::pending`) until the selection makes one, the prompt saying what is still
  wanted.
- A datum plane is drawn as a square centred where the world origin projects onto it, except one
  started from a face (`Datum::Plane` on `PlaneReference::Face`), which is centred over the middle
  of that face's box (`datum_tools::plane_middle`, every piece of a split face), and its Offset
  arrow stands there too. Display only: the plane's own origin, which sketches on it use, stays.
- A datum cannot switch between plane and axis, nor an extrusion and a revolve, since `SetFeatureKind`
  refuses a kind change (`document.md`). Outside sketch editing datums are picked as `Pickable::Datum`
  and tinted when failed; double-clicking one opens it.

## Reference images

- Insert reference image… (`Command::InsertImage`, `model.insert_reference_image`, no default key) is
  in the palette, the Model menu's Datums group and the Reference ribbon group's menu; it has no
  ribbon button, since the ribbon stays one row. Its offer (`Offers::reference_image`,
  `image_tools::target`) is the edited sketch's plane (`ImageTarget::Sketch`), else the one selected
  plane, datum or coordinate system plane or flat face (`datum_tools::chosen_plane`; a face at its
  middle, `primitive_tools::chosen_spot`), else XY at the origin; several planes refuse. It sends
  `FileCommand::InsertImage` (`app-files.md`), whose answer `image_tools::create` turns into one
  "Insert <file stem>" change adding a `ReferenceImage` at the bar, 100 mm wide
  (`DEFAULT_WIDTH`), `DEFAULT_IMAGE_OPACITY_PERCENT`, behind bodies, unlocked, named after the file
  (else "Image N"). It opens the image's panel unless a sketch is edited, which stays open.
- The panel (`image_panel.rs`, shared rows of `feature_fields`): a description of the picture's
  format and pixels with a "Preparing" line while it decodes or an error callout when it cannot be
  shown, for a sketch-plane image the sketch it lies on, Placed on (`plane_selector::row`, slot
  `Slot::ImagePlace`; a click in the view places the middle where the ray meets the plane,
  `image_tools::place_click`), Position X and Y, Angle, Flip left to right, Width or, once
  calibrated, Distance between the points (keys `("image-field", feature, "along" | "across" |
  "turn" | "width" | "distance")`), Calibrate by two points or Calibrate again and Size by width,
  Opacity (`image_panel::OPACITY_STEPS`, a stored value shown at the nearest step), Shows (Behind or
  In front of bodies) and Locked. Each is one "Edit <name>" `SetFeatureKind`.
- Calibrating (`Slot::ImageCalibration`) takes two clicks on the picture, each the ray meeting its
  plane read back as an `ImageSpot` (`image_tools::spot_under`; a click off the picture or
  meeting no plane warns and keeps choosing). The first is held in `SketchEditing`
  (`EditingCommand::CalibrateFrom`, also holding the image in `Picking::pending` so the prompt asks
  for the second); the second sets `ImageSize::Calibrated` with the distance the two points lie apart
  now, so nothing moves until the user types the real distance.
- While the first point is held the view shows it (`image_tools::calibration_guide`, kept in
  `ViewportState::calibration`, a `CalibrationGuide` that joins the overlay): a marker of
  `CALIBRATION_START_DIAMETER` at the point and, while the pointer is on the picture
  (`spot_under`; off it the band and label go, as a click would be refused), a band in
  `ScenePalette::measured` to where it points (`scene::add_calibration`) with its length in the
  picture's present scale at the middle (`LengthUnit::measured_length`, painted by `canvas::label`
  in `Chrome::measure` on the opaque canvas backdrop, announced as "calibration"). It follows the
  draft evaluation of the image when there is one and ends with the second click or Escape.
- While the image's panel is open and nothing is being chosen in the view (`Manipulator::Image`,
  `image_handles.rs`, `Handle::Image(ImageGrip)`) the picture carries three handles in
  `ScenePalette::handle`, drawn on the front layer, placed from the draft's values and the plane
  the image lies on (so they follow a preview at once, not after its recompute): a square at the
  middle (`Move`), a square on the corner of its up-and-across diagonal (`Scale`) and a knob on a
  stem standing `STEM_POINTS` beyond the middle of its top edge (`Turn`). None is shown with the
  picture's plane seen edge-on. Hits are on the UI thread (`ImageHandles::hit`: the stem within
  `HIT_POINTS`, then the corner square, then the middle square). A drag (`ImageDrag`) works on the
  plane: Move is a `place_handles::Slide` (steps, Ctrl free, snapping to corners, edge middles and
  round centres) setting Position X and Y; Turn adds the angle the pointer sweeps about the middle
  (tracked incrementally, so it passes a half turn) to Angle in steps of 5 degrees, or exactly to
  a point snapped to; Scale scales Width by the ratio of the pointer's distance along the
  diagonal to where it was grabbed, in steps, never below a hundredth of the width or over the
  largest model size, and for a calibrated picture the distance by the same ratio, so the two
  calibration points stay. Each preview is an `Action::Preview` and the release one "Edit
  <name>" `SetFeatureKind` through `manipulator::keeping_names`; a value named by a parameter
  sets that parameter (`Held`) and one that follows other parameters is driven: the handle does
  not drag and its hover says what drives it. Typing over a handle sets its fields (`x, y`,
  an angle, the width or the calibrated distance) as the panel does (`image_handles::typed`).
- `image_textures.rs` (`ImageTextures`, owned by `Model`) decodes each picture of the document on a
  thread of its own (`picture`, under `catch_unwind`) into a `PictureTexture` when the revision
  changes (`want`), wakes the app with the result (`poll`, from `Model::poll`) and forgets pictures
  the document no longer holds; the insert hands over the texture its read already made (`keep`), so
  a new picture is not decoded twice. Its `generation` joins the scene key (`Revisions::pictures`).
- The scene (`scene::Builder::reference_image`) draws each active, shown image (the open one even
  when hidden, from the draft while edited) from its `PlacedImage` and texture, with an outline in
  the datum colours while it is open, hovered, selected or has no texture yet. An unlocked image is
  `Pickable::Datum` of its feature outside sketch editing (selecting, opening and hiding it as a
  datum, every datum command refusing it as not a datum; it stays selected while shown and placed,
  `Pickable::is_available` testing it apart from datums, whose result it has not); a locked one, and every image while a
  sketch is edited, is never picked, so clicks reach the sketch and what lies behind it. Images count
  in fitting (`model_bounds`, `datum_points`) and hide with the datums (`visibility::Kind::Datums`).

## Coordinate systems

- Coordinate system (`Command::CoordinateSystem`, Datums group, no default key) takes from the
  selection (`datum_tools::frame_from_selection`) at most one point for its origin (else the
  origin), one axis, straight edge, round face, sketch line or another system's axis for its X axis
  and one plane, flat face or another system's plane for its XY plane, two of a kind refused with
  `DatumFromSelectionError::FrameChoices`. A missing axis is the principal axis lying flattest in
  the chosen plane, a missing plane the principal plane holding the chosen axis best (directions
  read through `measure::direction_of`), so defaults never stand square to each other. Origin, X
  axis and XY plane rows each have Use selected and Choose in the view (slots `FrameOrigin`,
  `FrameAxis`, `FramePlane`, `datum_panel::frame_change`).
- It is drawn (`scene::Builder::frame`) as a triad at its origin `FRAME_AXIS_SCALE` of the reference
  size long: an origin marker that is `Pickable::Datum` (selecting and opening the feature), an axis
  line per axis in the palette's axis colours (`Pickable::FrameAxis`) and a small square in the
  datum colours per plane (`Pickable::FramePlane`), tinted when failed. Those pickables are axes and
  planes wherever one is taken from the selection (`datum_tools` `plane_reference`,
  `axis_reference`, `chosen_plane`, `sketch_placement::DatumTarget`), so patterns, mirrors, splits,
  primitives, revolves, moves, datums and sketches use them, and they are listed in the pattern and
  move axis lists (`pattern_tools::listed_axes`) and every plane list (`datum_tools::listed_planes`,
  `plane_selector.rs`) for every system above the feature. Its origin marker is a point wherever one
  is taken from the selection (`PointReference::Frame`), so a datum point, plane or axis through a
  system's origin needs no point of its own.
- A move's Directions combo (World, or a coordinate system above it; shown once the model has one) sets
  `Move::frame`; the manipulator's arrows, squares and rings follow the system's axes
  (`Model::move_frame`, the world being `Plane::XY`). The scale's Centre in and the import's Placed in
  combos are the same row (`feature_fields::frame_row`).

## Sketches on faces and planes

- New sketch starts on the one selected principal plane, datum plane, coordinate system plane or
  flat face (`sketch_placement::sketch_target`, several refused with `SEVERAL_TO_SKETCH_ON`, as
  Place on the selection does); while choosing a plane a click on any of them does the same.
  Choosing also shows a New sketch card above the tree (`new_sketch_panel.rs`): a Plane combo
  (`plane_selector::combo`) of the principal planes and every datum and coordinate system plane
  before the bar (`datum_tools::listed_planes_at_the_bar`), each disabled with the reason
  `new_sketch_on_datum` gives when it cannot take a sketch, choosing one sending the same
  `EditingCommand` a click does; Cancel sends `CancelNewSketch`, as Escape does, so a plane is
  chosen without the pointer.
- The attachment is captured from the body's state where the sketch sits in the tree: a face made
  further down is refused with the reason, and one whose body is not recomputed that far says so
  (`body_state_before` tells the two apart). That state is the body's own part
  (`caditor_document::body_part`) of the last computed feature before that point making or changing
  it: any of `Feature::bodies` (so the half a split makes off and a body an extrusion also cuts),
  or for a separate piece its making feature, so every face of a piece or a split half can take a
  sketch or a hole. A sketch's row says what it lies on and offers Detach and Place on the
  selection. Detach (`sketch_placement::detach`, through `TransactionBuilder::detach_sketch`) also
  unlinks every projection whose source names a feature no longer in the document
  (`SketchFeature::projections_from_missing`), settled from the sketch's last result, so a sketch
  left failing by a deleted body keeps its curves where they were shown and recomputes. An
  unattached sketch with such projections (`SketchFeature::can_detach`) shows
  `feature_tree::FOLLOWS_DELETED` with the same Detach ("Detach <sketch> from what was deleted"),
  and its failure's remedy says to detach it (`Upstream::Deleted::sketch_detachable`).
- The face's reference is resolved there through `caditor_document::face_pieces`, the one
  `Resolution` every feature takes: one face is captured afresh in that state; pieces of one face
  the reference cannot tell apart (both cut faces of half a split ring share name and neighbours)
  keep the captured reference and its plane, which `FaceAttachment::resolve` accepts while they lie
  in one plane, so nothing is told apart by position; pieces in different places are refused as
  `AttachmentError::Ambiguous` naming how many, and a missing face as made after this point.
  `surface_at` refuses pieces of one face (`Pieces`), since its users (curved ends, round targets,
  holes on a curve) need one face. A datum on an edge or corner the state cannot tell apart is
  refused in the same words for edges and corners (`EdgeAmbiguous`, `CornerAmbiguous`); an edge
  missing there is made after this point.
- A sketch started or placed on a face lines its axes up with the world, as Fusion 360 does:
  `sketch_placement::sketch_face_at` (`sketch_face_in` for the MCP server) captures the face and
  turns its frame by `FaceTurn::lining_up_with_the_world`, kept on the `SketchFace` (`document.md`).
  New sketch, Place on the selection, Hole on a face (and moving a hole's point to another face),
  Loft and Sweep from a face all take it, so a face of a body turned 45° about Z gives a sketch whose
  x axis is the world X, not the face's own edge direction
  (`a_sketch_started_on_the_face_of_a_turned_body_lines_up_with_the_world_axes`). Datums, mates,
  splits and every other face pick still take the plain `attachment_at`.
- Every refused New sketch (including a click on a curved face while choosing) and every Fillet,
  Chamfer, Shell or datum that cannot be created leaves a notice with the reason.
- What draws or maps onto a sketch takes its plane from the solved result (`scene::sketch_plane`,
  `Model::displayed_sketch`), since an attached sketch's stored plane is where it was placed.
