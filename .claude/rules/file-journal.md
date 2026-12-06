---
paths:
  - "crates/caditor-file/src/journal.rs"
  - "crates/caditor-file/src/lock.rs"
  - "crates/caditor-file/src/storage.rs"
  - "crates/caditor-file/src/settings.rs"
  - "crates/caditor-file/src/recent.rs"
  - "crates/caditor-file/src/recovery.rs"
  - "crates/caditor-file/src/paths.rs"
  - "crates/caditor-file/src/logs.rs"
  - "crates/caditor-file/src/crash.rs"
  - "crates/caditor-file/tests/**"
  - "crates/caditor-file/src/tests/journal_during_saves.rs"
  - "crates/caditor-file/src/tests/journal_writers.rs"
  - "crates/caditor-file/src/writer.rs"
  - "crates/caditor-file/src/os/**"
---

# Journal, storage, preferences and recovery

## Recovery journal

- Model container (`file-format.md`): header, snapshot of the last saved state, one chunk per change
  (`apply`, `undo`, `redo`). Replay stops at the first damaged chunk and goes through an `Editor`,
  so undo history is restored.
- `JOURNAL_VERSION` is 1. Decoding fails as `UnreadableJournal`: `Damaged`, `FromNewerVersion`,
  `FromEarlierBuild` for a journal of a development build before version 1 (magic
  `\x89CJL\r\n\x1a\n`), or `OverBudget` below. Each is handled alike: never offered, set aside by
  `journal_for`.
- Decoding charges one `binary::Budget` (`MAX_DECOMPRESSED` unpacked bytes, as loading a model)
  across the header, the snapshot and every entry in order, since journals are read on every open
  and at startup. A header or snapshot past it fails as `UnreadableJournal::OverBudget`; an entry
  past it stops the entries there like a damaged one, keeping all before
  (`JournalContents::entries_over_budget`, which the recovery issue words as too large rather than
  damaged; `a_journal_unpacking_past_the_memory_budget_is_recovered_up_to_it`). Every shipped
  version keeps journals in the format corpus (`file-format.md`).
- The journal carries no preview picture (`file-format.md`): a picture pictures a saved file, and a
  journal restores unsaved work, so the file written when a recovered session is saved draws its
  own. `SaveRequest::preview` reaches only the model file; the worker hands it to `SaveOptions` and
  the journal rewrite after the save is untouched by it. The worker syncs the journal before a save;
  the save's own thread waits for the picture (at most `PREVIEW_PATIENCE`, only while the drawing is
  still running), and appends never wait for it (`Storage` below).
- Undo and redo are journaled by reference when possible (`UndoLast`, `RedoNext`), so undoing an
  import never repeats its STEP text; the storage worker follows the journal in a `Mirror`.
- A reference image's picture is written into a journal once: the worker keeps the digests the file
  holds (`WrittenPictures`: the base's pictures, set by each rewrite in `encode_journal_noting`,
  added to by each append in `encode_entry_sharing`), and a journaled `insert_feature` or
  `set_feature_kind` of a picture already there holds only its digest. Decoding gives entries the
  pictures of the base and of the entries before them (`restore_transaction_with`), so changing an
  image's opacity journals a few bytes, not the picture. Anything the mirror cannot follow is
  written whole and the mirror stops until the next save. Replay resolves references, so
  `Recovered::entries` hold whole transactions.
- Rebase: once bytes appended since the last rewrite exceed both
  `StorageConfig::rebase_journal_after` and that rewrite's size, the mirror's document becomes the
  snapshot, its entries are counted in `folded` and dropped, and `Report::Rebased` hands the app the
  new base. Undo steps of folded changes are not recovered. It is a background job like a save
  (below): entries recorded while it runs follow the new snapshot.
- A rebased snapshot is a `RebasedSnapshot` chunk, never a plain `Snapshot`: it is not the saved
  state, so the scan must not delete it as unchanged. A recovered session with folded changes has no
  known saved state (`Model::saved` is `None`), so it stays modified.
- A plain snapshot is the saved state, so one failing its checksum does not withhold later entries:
  when the header says nothing was folded (`folded` is 0) and the model file's head digest equals
  the header's `on_disk`, `decode_journal_with` takes the file as the base
  (`recovery::model_as_last_saved`), replays the entries onto it and adds an issue. A damaged
  `RebasedSnapshot`, or a plain one whose model changed, is treated as unreadable (below).
- The header carries the path as raw bytes (`file`, `os::path_bytes`: Unix bytes, WTF-8 on Windows),
  whether the file loaded with problems (a recovered session still keeps the damaged original on its
  first save), and `on_disk`, the head digest of the file last loaded or saved, so a recovered
  session notices an outside change. The worker passes it as `SaveOptions::unless_changed_from`
  unless the request says `replace_outside_changes`, and reports `Report::ChangedOnDisk`.
- The header names its writer (`writer`, `WriterRecord`, written only by this version on; older
  readers skip it): the machine and boot as app-specific ids, the first 32 hex digits of
  `blake3::derive_key` over the OS id (`os::machine_ids`: `/etc/machine-id`, then
  `/var/lib/dbus/machine-id`, `MachineGuid` on Windows; `os::boot_ids`: Linux `boot_id`, the
  Windows `BootId` counter) with a caditor context per id, as systemd's app-specific machine id, so
  no raw id, host or user name is stored; and the process id. Without an OS machine id (a bare
  container has none) caditor keeps a random one of its own, 128 bits from std's OS-seeded
  `RandomState` through blake3, in `machine-id` in the per-user state directory, never beside a
  model, created once by linking it into place, so the first two sessions agree, and replaced when
  damaged (`writer::kept_machine_id`); it is hashed like the OS one. An id that still cannot be had
  is left out. Test builds read `CADITOR_PRETEND_NO_MACHINE_ID`, naming the folder to keep that id
  in, to run as such a system (CI's `ubuntu:22.04` container is one). `JournalWriter::of` judges it against this session: `EndedHere` when both name the same
  machine and either another boot or a process that is ours or gone (`os::process_running`);
  `RunningHere` for this machine and boot with a process still running (or none named);
  `AnotherComputer` for another machine; `Unknown` without a writer (every journal before it) or
  with a machine id missing on either side.
- Chunks are read only after a crash, so they are packed at zstd `Level::FAST`
  (`push_packed_for_recovery`), about 4x quicker than the saved model's `Level::BALANCED` for some
  30% more bytes. Frames do not record the level, so either reads alike.
- New edit kinds do not bump `JOURNAL_VERSION`: an older reader stops at the first entry it cannot
  read, keeping all before.
- Lives at `.<name>.journal` next to the file, else under `recovery_dir` (untitled documents, or a
  name too long). Takes the model's permissions, owner-only when untitled. On Windows it is hidden
  and never read-only (`windows.md`).

## Locks and placement (`lock.rs`)

- The owner holds an exclusive lock, which is how the scan and other instances tell live from
  orphaned; read-only journals get a shared one. Taken on read-write handles, since NFS emulates
  `flock` with byte-range locks needing a writable descriptor.
- Windows locks are mandatory: only the holder reads a locked journal, through its own handle.
  Identity is `os::FileKey` (dev and inode on Unix, `FileId` on Windows).
- A spawned child shares locked descriptors until it execs, so unit tests never spawn processes; the
  one that does is `tests/crash_flush.rs`, in a binary of its own.
- `crash::protect` installs the panic hook and a SIGTERM/SIGHUP/SIGINT handler that flush the
  journal through a `PanicFlush` before exit; on Windows a console close handler, plus
  `crash::flush_when_the_session_ends` once the app has a window (`windows.md`). It lives here, not
  in the app, so `tests/crash_flush.rs` links only this crate and a test build never compiles the
  app crate a second time outside test mode (`build.md`). The test re-runs its binary as a child
  that panics, raises SIGTERM (Unix only) or is killed, and checks a recovery scan restores every
  change, running a real storage worker.
- A journal is put in place only by linking where none exists, or renaming over the inode the writer
  holds locked and has checked is still at that path, so two windows cannot take one path from each
  other. The owner rechecks the path after every sync, else reports itself unprotected and retakes
  it when it can. Saving to another path is refused while another window holds that model's journal.

## `Storage`

- One worker thread per open document owns the journal and fsyncs it after each batch of commands. A
  save, a Keep and a rebase are jobs, each run on a `saving` thread of its own, so the worker keeps
  appending and syncing records and answers a flush at once while one runs: a crash flush
  (`crash.rs`, `FLUSH_TIMEOUT`) never waits behind a save of many seconds. One job runs at a time; a
  Save, Keep or Close arriving meanwhile waits in `Busy::waiting` and is handled in order once it
  finishes. A job that cannot get a thread runs on the worker.
- The save's snapshot is the document its request carries, so the entries recorded after the request
  in the channel are exactly those made after it. The worker keeps them whole while the job runs
  (`Busy::since`); a save queued behind the job keeps only those after its own place in the queue
  (`Queued::Journaled`). A finished save or rebase makes its document the base and logs those
  entries again through a fresh `Mirror` (`restart_from`), since an `UndoLast` logged against the
  old history has nothing to undo on the new base, then writes them after the new snapshot.
- The job also prepares the next journal: it encodes the header and snapshot and writes them to a
  locked, synced temporary beside the first candidate not held elsewhere (`JournalPlan::prepare`,
  `Staged`). The worker appends the entries made meanwhile, syncs and renames it into place
  (`install_prepared`), so only those bytes and a rename hold up appends. A failure to prepare or
  install falls back to the worker rewriting the whole journal.
- Until that rename the old journal holds the old base and every entry, those made during the save
  included, so a crash at any point restores them all; a failed or refused save changes nothing in
  it. A crash after the model was replaced but before the rename leaves a journal whose `on_disk`
  differs from the file, offered as after any outside change, still with every edit.
- A job runs under `catch_unwind` (`Job::run_contained`), so a panic in it never leaves the worker
  waiting: it finishes as `Finished::Stopped`, reported as `SaveError::StoppedUnexpectedly` or
  `KeepVersionError::StoppedUnexpectedly`; a rebase that stops leaves the journal as it is and waits
  for another `rebase_journal_after` of appends before trying again.
- A job reports back as `Command::Finished` on the worker's own channel. The worker holds a sender
  for that until the `Storage` is dropped (`Command::Released`), so it still stops once the
  `Storage` and every `Flusher` are gone.
- Tests hold jobs at a `JobGate` (`StorageConfig::jobs`, test builds only), or make the next ones
  panic, to record, flush, save again or fail while a save is in flight
  (`src/tests/journal_during_saves.rs`). A test that needs the journal as it is while the worker
  lives has the worker copy it (`Storage::copy_journal`, test builds only) through its own handle,
  since a copy by path fails on Windows against the held lock.
- After a write error (`Report::JournalFailed`) it keeps the lock, stops appending and rewrites the
  whole journal until it succeeds (`Report::JournalRestored`), waiting `RETRY_INTERVAL` after the
  first failure and doubling the wait after each further one up to `RETRY_CEILING` of 30 s
  (`Backoff`, reset by a written journal; the ceiling is kept short because the journal's promise is
  a crash losing seconds, so a freed disk is used again within half a minute). A rewrite first drops
  the candidates another window holds and gives up as `JournalFailure::InUseElsewhere` without
  encoding when none is left, so a location held elsewhere costs a lock check, not the whole
  snapshot. A flush still retries at once. A replaced journal is removed only once the new one is
  written.
- A worker that stops (a command or a poll finds its channels closed) is replaced by the app
  (`Model::restart_storage`) with the model's base and every entry since it, so no entry is lost; a
  save in flight is reported as failed. An untitled document's new worker names a new journal and
  removes the dead worker's (`Storage::untitled_journal`, `Start::replaces`), so the stop leaves one
  journal to recover, not two. The `test-support` feature adds `Storage::stop`, which the app's
  tests enable as a dev-dependency, to stop a worker on command.
- When no worker can start (no thread), the model is unprotected
  (`JournalFailure::WriterUnavailable`) and nothing is journalled: the entries stay in the `Model`
  and reach the journal only once a worker starts. Each Save tries to start one first; if that fails
  too, the one exception to the UI thread never touching files applies: `save_without_worker` writes
  the file on the calling thread through the same `save_with` as a job (same checks, version
  history, atomic replace), under `catch_unwind` as `SaveError::StoppedUnexpectedly`, without a
  preview (no frame can draw one while it waits), and the notice says it was saved slowly because
  the writer could not start. A worker that starts later clears `WriterUnavailable` and takes the
  saves again (`Model::refuse_storage_worker`, test builds only, makes starting fail).
- A worker started for another model (`Start::after`, the previous worker's `Closing`) waits up to
  `PREDECESSOR_TIMEOUT`, then completes its `Handover` (`Storage::handover`); anything inspecting
  journals for that model's file waits on it first, since until then the previous worker still holds
  the lock and the file would be judged open in another window.
- A fallback journal is named by a hash of the model's path identity (`os::journal_identity`: the
  path as is on Unix, the case-folded final path on Windows); `paths::journals_for` gives the
  adjacent journal and that one, and a journal's marker is named the same way (`journal_marker`).
- A `Flusher` lets the panic hook and the termination handlers (signals, closing console, end of a
  Windows session) wait for pending entries, never for a job in flight; to wait for a save, wait for
  its report.

## Preferences and recent files (`settings.rs`, `recent.rs`)

- `Settings`: JSON `preferences.json` in `config_dir`, read leniently (`load` falls back to
  defaults), written atomically; unknown keys are kept, so an older caditor never erases a newer
  one's settings. Recent files are the same design in the state directory; non-UTF-8 paths are
  stored as byte arrays. A file is listed once, compared with `os::same_file_path` (exact on Unix;
  by component, ignoring case on Windows), the latest spelling kept.
- Windows save only what they changed (`save_changes`), re-reading the file under an advisory lock
  (`lock::locked_update`: polled up to `UPDATE_LOCK_WAIT`, then the update proceeds unlocked with a
  warning rather than losing the change), so windows keep each other's changes.
- An unreadable file is kept as `<stem>.unreadable...` before it is replaced.
- A failed update is an `UpdateFailure`: `Reading` (`ReadFailure`) for the file merged into,
  `Writing` (`WriteFailure`, `FolderIsAFile` when a file stands where the folder should be) for the
  folder, kept copy and write, `Encoding` for the JSON, so the app words it.

## Recovery (`recovery.rs`: `scan`, `journal_for`)

- Inspects unlocked journals in the recovery directory, next to recent files and wherever a marker
  names one: a journal next to its model leaves an `adjacent-<hash>.location` marker in the recovery
  directory, removed with the journal, so a crashed model's unsaved work is offered even when no
  recent file names it.
- The scan deletes journals with nothing to recover (no net change or already in the file, every
  entry read) and returns the rest with a replayed `Editor`; one with unreadable entries (damaged,
  or newer) is offered, never deleted. Only a journal `EndedHere` is ever deleted that way: any
  other is offered even with no changes, carrying its `Recovered::writer`, since locks are local
  and a sync client (OneDrive, Dropbox) carries a removal back to the computer still using it
  (`tests/journal_writers.rs`). Before deleting, the locked file is compared with the path by
  inode, so a journal an owner renamed into place meanwhile is left alone.
- `discard` removes a journal no window holds, comparing by inode the same way: already gone is
  `Ok`, held or replaced by another window is `DiscardError::InUse`, other failures are `Reading` or
  `Removing` with the worded `ReadFailure` or `WriteFailure`.
- A journal of an unreadable model (bad header or snapshot, a newer journal version, or one from an
  earlier build) is renamed by `journal_for` to `<journal>.<seconds>.unreadable` before the new
  journal takes its place (`FileJournal::SetAside`), and opening reports where; one whose header
  still reads and names a writer other than `EndedHere` is left where it is instead, untouched and
  not offered (nothing in it can be restored here).
- `journal_for` returns this computer's recoverable journal before another writer's, inspecting
  every candidate; `journal_for_keeping` skips the journals the user chose to keep for their writer.
  The storage worker never writes over an existing journal whose header names a writer other than
  `EndedHere` (`recovery::left_for_its_writer`, reading at most `HEADER_REACH` of it), save the one
  it was started to replace (`Start::replaces`, a journal restored here): it journals at the next
  candidate, the fallback under `recovery_dir`, so both survive, and fails as
  `JournalFailure::LeftForItsWriter` when none is left. The same holds when a sync client puts
  another computer's journal over the one this window holds: the recheck after a sync finds it
  moved and the rewrite goes to the fallback. The scan removes
  those after `paths::SET_ASIDE_KEPT_SECONDS`; until then it inspects them like any journal, so the
  newer caditor that wrote them offers them for restoring, and `journal_for` offers the newest
  readable one when its own journal holds nothing (`Start::replaces`).

## Session logs (`logs.rs`)

- `SessionLog` writes an owner-only, append-only log per session in the state directory, stopping at
  `MAX_LOG_SIZE`; `ended_unexpectedly` lists other logs whose process is gone and whose last line is
  neither the end nor the reported line (`os::process_running`); `prune_logs` keeps the `LOGS_KEPT`
  newest and never removes a running process's.
