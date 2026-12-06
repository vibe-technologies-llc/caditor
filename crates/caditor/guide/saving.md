# Saving and recovery

## Saving

{command:file.save} writes the model to its `.caditor` file; {command:file.save_as} writes it under
a new name. A model never saved is proposed under the Title set in
{command:file.properties}, "Untitled" without one, and its exports are proposed the same way. The
title shows Unsaved, and the window's title a `*`, while there are changes not yet
saved. Closing, opening another model or quitting asks first: Save, Cancel, or close without saving.
Quitting while an export is being written waits for it: **Don't quit** (or Escape) keeps caditor
open, and an export that can be stopped offers to cancel it and quit. If writing to the disk takes
longer than a few seconds, **Quit anyway** appears. Quitting while the model is being saved waits
for that save and then closes; if the save fails, it asks as usual and your unsaved work stays
protected. A change that lands while caditor is closing, such as a calculation finishing, is asked
about before caditor closes.
It asks even when the model was saved as you started, if it changed while the file dialog was open
or caditor waited for an export, such as an import finishing meanwhile. Closing the window while
a file dialog is open asks too, and Save there stops waiting for that dialog and asks where to
save; cancelling that leaves the window open. A Save as or export whose file you chose before
another model was opened writes nothing and says so; choose the file again.

A save also keeps a small picture of the model's bodies in the file, drawn the way the 3D view shows
them now but from the model's home view, without sketches or reference planes. [Home](cloud) shows it
on the model's tile in your recent files. It is only a picture: if it cannot be drawn the save still
happens without one, and a model with no bodies has none.

A save never overwrites the file in place. caditor writes a new copy beside it, makes sure it is on
the disk and only then puts it in place, so a crash or a full disk during a save leaves the old file
whole. If a virus scanner or a sync program holds the new copy so that it cannot be put in place,
caditor tries again and never removes it while the old file is gone; should it still fail, it
keeps the model and its versions beside it as `model.kept.caditor` (for a model named
`model.caditor`), which later saves leave alone, and the message names that file. Rename it to the
model's name to carry on from it. If another program changed the file since you opened it, the save asks whether to save a
copy or replace it; replacing keeps the other contents as a [version](version-history). If you
open or start another model before answering, the question is dropped and the file keeps what the
other program saved.

You do not have to wait for a save to find out. Whenever you come back to the caditor window, it
looks at the model's file in the background, and if another program, such as a sync client or
caditor on another computer, saved over it, a notice at the top of the 3D view says so until you
answer it. **Reload** ({command:file.reload_from_disk}) opens the file as it is now in place of the
model shown, just as opening it would. With changes not yet saved, Reload asks first: **Save a
copy…** keeps them in a file of their own and then reloads, **Reload and discard** loses them, and
Cancel keeps editing. **Dismiss** ({command:file.dismiss_outside_change}) keeps editing too; the
notice comes back only if the file changes again, and saving still asks before replacing it. If
the file was moved or deleted, or can no longer be read, the notice says so without Reload, and
saving writes the file again.

A model holds at most 10,000 parameters and features in all, the most a model file is opened
with. A change that would take it past that, such as adding or pasting features or importing
parameters or bodies, is not made and says so; delete some first, or split the work between
models.

{command:file.revert} throws away the changes since the last save in one step; Undo brings them
back.

## Opening

{command:file.open} starts in the folder a model was last opened from. File › Open recent lists the
models opened or saved lately. One that cannot be found any more is shown greyed out with "(not
found)"; opening it anyway says why and takes it off the list. One that is there but cannot be
reached, on a share that is offline or in a folder you may no longer open, stays listed for when it
can be reached again. Hover an entry for its remove button to take it off the list alone, or use {command:file.forget_recent_1} and its numbered neighbours;
the file itself is never touched.

## The recovery journal

From the first change, every change is also written to a hidden journal beside the file (for an
untitled model, in caditor's own folder), within seconds, also while a save is running. If
caditor, the computer or the power fails, the next start offers to restore the unsaved work, undo
history included; {command:file.recover} offers it again later. You can discard individual entries
or choose **Discard all…** in the recovery dialog to permanently clear every listed recovery entry
at once after confirming. Saving clears what the journal
held up to the save; changes made while it ran stay in the journal. Discarding
changes that another caditor window has meanwhile restored or discarded simply takes them off the
list. Opening a model while caditor is still looking for unsaved work waits for that look to end,
and work you restore or discard meanwhile is not offered a second time.
If the journal's own copy of the model is damaged but the saved file is still the one it was
kept beside, the changes are restored onto that file, and the report says so.

A journal remembers which computer and which session wrote it. In a folder a sync service such as
OneDrive or Dropbox shares with other computers, a journal written on another computer, by another
caditor still running on this one, or by a caditor too old to say where it ran, is never removed,
set aside or restored without asking: the recovery dialog lists it with a note saying where it came
from, even when it holds no changes. **Restore here** takes the changes into this window, **Discard…**
deletes them (the other computer loses them too), and **Keep them and open** opens the model as last
saved and leaves them where they are, while this window keeps its own journal in caditor's folder.
**Discard all…** clears only the entries made on this computer.

When the journal cannot be written, for example on a full or read-only disk, the status bar shows
**Not protected** until it can be written again. Save soon, or Save as somewhere else.

## Damaged files

A damaged file opens with everything that can still be read, and a report says what was lost; one
bad feature never stops the rest from opening. Saving keeps a copy of the damaged original.

See also [version history](version-history), [exporting](exporting), [templates](templates) and,
on Windows, [Microsoft Defender](windows-defender).
