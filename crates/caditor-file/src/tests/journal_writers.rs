use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use caditor_document::{Document, Editor};
use tempfile::TempDir;

use super::{WAIT, config, corrupt_chunk, crash, files_in, record_session, sample, untitled};
use crate::{
    FileJournal, JournalEntry, JournalWriter, Start, Storage,
    binary::JOURNAL_MAGIC,
    discard,
    journal::{JournalHead, Logged, decode_journal, encode_journal_by},
    journal_for, journal_for_keeping, paths, save, scan,
    writer::{WriterRecord, tests::corpus_writer},
};

fn corpus_journal(name: &str) -> Vec<u8> {
    fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("corpus/journal-1")
            .join(name),
    )
    .unwrap()
}

struct Beside {
    dir: TempDir,
    model: PathBuf,
    adjacent: PathBuf,
    recovery: PathBuf,
    base: Document,
}

impl Beside {
    fn saved_model() -> Self {
        let dir = TempDir::new().unwrap();
        let model = dir.path().join("model.caditor");
        let recovery = dir.path().join("recovery");
        let base = sample();

        save(&base, &model, false).unwrap();

        let adjacent = paths::adjacent_journal(&model).unwrap();
        Self {
            dir,
            model,
            adjacent,
            recovery,
            base,
        }
    }

    fn fallback(&self) -> PathBuf {
        paths::fallback_journal(&self.model, &self.recovery)
    }

    fn journal_by(&self, writer: Option<WriterRecord>, changed: bool) -> Vec<u8> {
        let head = JournalHead {
            file: Some(&self.model),
            on_disk: None,
            loaded_with_problems: false,
            folded: 0,
        };
        let mut editor = Editor::new(self.base.clone());

        let entries = if changed {
            let change = super::edit_width(editor.document(), "70 mm");

            editor.apply(change.clone()).unwrap();
            vec![Logged::Entry(JournalEntry::Apply(change))]
        } else {
            Vec::new()
        };

        encode_journal_by(writer, &head, &self.base, &entries).unwrap()
    }

    fn leave(&self, writer: Option<WriterRecord>, changed: bool) -> Vec<u8> {
        let bytes = self.journal_by(writer, changed);

        fs::write(&self.adjacent, &bytes).unwrap();
        bytes
    }

    fn start(&self, replaces: Option<PathBuf>) -> Storage {
        let start = Start {
            file: Some(self.model.clone()),
            replaces,
            ..untitled(&self.base)
        };
        Storage::spawn(config(&self.dir), start, || {}).unwrap()
    }

    fn scan(&self) -> Vec<crate::Recovered> {
        scan(Some(&self.recovery), std::slice::from_ref(&self.model))
    }
}

fn kept(journal: &Path) -> BTreeSet<PathBuf> {
    BTreeSet::from([journal.to_path_buf()])
}

#[test]
fn a_journal_names_the_machine_boot_and_process_that_wrote_it() {
    let beside = Beside::saved_model();

    let storage = beside.start(None);

    assert!(storage.flusher().flush(WAIT));

    let written = decode_journal(&fs::read(&beside.adjacent).unwrap()).unwrap();

    crash(storage);

    assert_eq!(written.writer, Some(WriterRecord::here()));
    assert_eq!(written.writer.unwrap().process, Some(std::process::id()));
}

#[test]
fn another_computers_journal_with_nothing_to_recover_is_offered_never_swept() {
    let beside = Beside::saved_model();

    let bytes = beside.leave(Some(WriterRecord::another_computer()), false);
    let offered = beside.scan();

    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].journal, beside.adjacent);
    assert_eq!(offered[0].writer, JournalWriter::AnotherComputer);
    assert_eq!(offered[0].changes(), 0);
    assert_eq!(fs::read(&beside.adjacent).unwrap(), bytes);
}

#[test]
fn another_computers_changes_are_offered_by_the_scan_and_when_opening_and_kept() {
    let beside = Beside::saved_model();

    let bytes = beside.leave(Some(WriterRecord::another_computer()), true);
    let offered = beside.scan();
    let FileJournal::Recoverable(opening) = journal_for(&beside.model, Some(&beside.recovery))
    else {
        panic!("another computer's changes should be offered when the model opens");
    };

    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].writer, JournalWriter::AnotherComputer);
    assert_eq!(offered[0].changes(), 1);
    assert_eq!(opening.journal, beside.adjacent);
    assert_eq!(opening.writer, JournalWriter::AnotherComputer);
    assert_eq!(fs::read(&beside.adjacent).unwrap(), bytes);
}

#[test]
fn opening_beside_a_kept_journal_of_another_computer_journals_elsewhere_and_leaves_it() {
    let beside = Beside::saved_model();

    let bytes = beside.leave(Some(WriterRecord::another_computer()), true);
    let opening = journal_for_keeping(
        &beside.model,
        Some(&beside.recovery),
        &kept(&beside.adjacent),
    );

    assert!(matches!(opening, FileJournal::None));

    let storage = beside.start(None);
    let mut editor = Editor::new(beside.base.clone());

    record_session(&storage, &mut editor);
    crash(storage);

    assert_eq!(fs::read(&beside.adjacent).unwrap(), bytes);
    assert!(beside.fallback().is_file());

    let FileJournal::Recoverable(ours) = journal_for(&beside.model, Some(&beside.recovery)) else {
        panic!("this computer's crashed session should be offered");
    };

    assert_eq!(ours.journal, beside.fallback());
    assert_eq!(ours.writer, JournalWriter::EndedHere);
    assert_eq!(ours.editor.document(), editor.document());

    let mut offered: Vec<(PathBuf, JournalWriter)> = beside
        .scan()
        .into_iter()
        .map(|recovered| (recovered.journal, recovered.writer))
        .collect();

    offered.sort_by(|first, second| first.0.cmp(&second.0));

    let mut expected = vec![
        (beside.adjacent.clone(), JournalWriter::AnotherComputer),
        (beside.fallback(), JournalWriter::EndedHere),
    ];

    expected.sort_by(|first, second| first.0.cmp(&second.0));

    assert_eq!(offered, expected);
}

#[cfg(unix)]
#[test]
fn another_computers_journal_arriving_over_ours_is_left_and_ours_moves_to_the_fallback() {
    let beside = Beside::saved_model();

    let storage = beside.start(None);

    assert!(storage.flusher().flush(WAIT));
    assert!(beside.adjacent.is_file());

    let arriving = beside.journal_by(Some(WriterRecord::another_computer()), true);
    let synced = beside.dir.path().join("synced");

    fs::write(&synced, &arriving).unwrap();
    fs::rename(&synced, &beside.adjacent).unwrap();

    let mut editor = Editor::new(beside.base.clone());

    record_session(&storage, &mut editor);
    crash(storage);

    assert_eq!(fs::read(&beside.adjacent).unwrap(), arriving);

    let FileJournal::Recoverable(ours) = journal_for(&beside.model, Some(&beside.recovery)) else {
        panic!("this computer's crashed session should be offered");
    };

    assert_eq!(ours.journal, beside.fallback());
    assert_eq!(ours.editor.document(), editor.document());
}

#[test]
fn discarding_another_computers_journal_removes_it() {
    let beside = Beside::saved_model();

    beside.leave(Some(WriterRecord::another_computer()), true);

    let offered = beside.scan();

    discard(&offered[0].journal).unwrap();

    assert!(!beside.adjacent.exists());
    assert!(beside.scan().is_empty());
    assert!(matches!(
        journal_for(&beside.model, Some(&beside.recovery)),
        FileJournal::None
    ));
}

#[test]
fn restoring_another_computers_journal_here_takes_its_place() {
    let beside = Beside::saved_model();

    beside.leave(Some(WriterRecord::another_computer()), true);

    let FileJournal::Recoverable(recovered) = journal_for(&beside.model, Some(&beside.recovery))
    else {
        panic!("another computer's changes should be offered");
    };
    let start = Start {
        file: recovered.file.clone(),
        base: recovered.base.clone(),
        entries: recovered.entries.clone(),
        replaces: Some(recovered.journal.clone()),
        ..untitled(&beside.base)
    };
    let storage = Storage::spawn(config(&beside.dir), start, || {}).unwrap();

    assert!(storage.flusher().flush(WAIT));

    crash(storage);

    let rewritten = decode_journal(&fs::read(&beside.adjacent).unwrap()).unwrap();

    assert_eq!(rewritten.writer, Some(WriterRecord::here()));
    assert!(!beside.fallback().exists());
}

#[test]
fn this_computers_journal_with_nothing_to_recover_is_swept_and_replaced_as_before() {
    let beside = Beside::saved_model();

    beside.leave(Some(WriterRecord::here()), false);

    assert!(beside.scan().is_empty());
    assert!(!beside.adjacent.exists());

    beside.leave(Some(WriterRecord::here()), true);

    let FileJournal::Recoverable(recovered) = journal_for(&beside.model, Some(&beside.recovery))
    else {
        panic!("this computer's changes should be offered");
    };

    assert_eq!(recovered.writer, JournalWriter::EndedHere);

    discard(&recovered.journal).unwrap();
    beside.leave(Some(WriterRecord::here()), false);

    let storage = beside.start(None);

    assert!(storage.flusher().flush(WAIT));

    crash(storage);

    assert!(!beside.fallback().exists());
    assert!(beside.adjacent.is_file());
}

#[test]
fn a_journal_naming_no_writer_is_treated_as_possibly_another_computers() {
    let beside = Beside::saved_model();

    let bytes = beside.leave(None, false);

    assert_eq!(decode_journal(&bytes).unwrap().writer, None);

    let offered = beside.scan();

    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].writer, JournalWriter::Unknown);
    assert_eq!(fs::read(&beside.adjacent).unwrap(), bytes);

    let FileJournal::Recoverable(opening) = journal_for(&beside.model, Some(&beside.recovery))
    else {
        panic!("a journal of unknown origin should be offered when the model opens");
    };

    assert_eq!(opening.writer, JournalWriter::Unknown);

    let storage = beside.start(None);

    assert!(storage.flusher().flush(WAIT));

    crash(storage);

    assert_eq!(fs::read(&beside.adjacent).unwrap(), bytes);
    assert!(beside.fallback().is_file());
}

#[test]
fn journals_written_before_the_writer_was_recorded_decode_with_no_writer_and_are_kept() {
    let shipped = corpus_journal("every-edit.journal");
    let named = corpus_journal("written-by.journal");

    assert_eq!(decode_journal(&shipped).unwrap().writer, None);
    assert_eq!(
        decode_journal(&named).unwrap().writer,
        Some(corpus_writer())
    );

    let dir = TempDir::new().unwrap();
    let recovery = dir.path().join("recovery");

    fs::create_dir(&recovery).unwrap();

    let journal = recovery.join("untitled-1-2.journal");

    fs::write(&journal, &shipped).unwrap();

    let offered = scan(Some(&recovery), &[]);

    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].writer, JournalWriter::Unknown);
    assert_eq!(fs::read(&journal).unwrap(), shipped);
}

#[test]
fn an_unreadable_journal_of_another_computer_is_left_where_it_is() {
    let beside = Beside::saved_model();

    let readable = beside.journal_by(Some(WriterRecord::another_computer()), true);
    let snapshot = 1;

    let damaged = corrupt_chunk(&readable, &JOURNAL_MAGIC, snapshot);

    fs::write(&beside.adjacent, &damaged).unwrap();

    assert!(matches!(
        journal_for(&beside.model, Some(&beside.recovery)),
        FileJournal::None
    ));
    assert!(beside.scan().is_empty());
    assert_eq!(fs::read(&beside.adjacent).unwrap(), damaged);

    let storage = beside.start(None);

    assert!(storage.flusher().flush(WAIT));

    crash(storage);

    assert_eq!(fs::read(&beside.adjacent).unwrap(), damaged);
    assert!(
        !files_in(beside.dir.path())
            .iter()
            .any(|name| name.ends_with(".unreadable"))
    );
}

#[cfg(unix)]
#[test]
fn a_journal_of_a_session_still_running_on_this_computer_is_left_for_it() {
    const ALWAYS_RUNNING: u32 = 1;

    let beside = Beside::saved_model();

    let running = WriterRecord {
        process: Some(ALWAYS_RUNNING),
        ..WriterRecord::here()
    };
    let bytes = beside.leave(Some(running), false);
    let offered = beside.scan();

    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].writer, JournalWriter::RunningHere);
    assert_eq!(fs::read(&beside.adjacent).unwrap(), bytes);
}
