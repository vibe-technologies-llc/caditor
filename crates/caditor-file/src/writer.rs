use std::{
    collections::hash_map::RandomState,
    fs::{self, OpenOptions},
    hash::BuildHasher,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{os, paths, save::write_privately};

const MACHINE_CONTEXT: &str = "caditor 2026-12-06 recovery journal machine";
const BOOT_CONTEXT: &str = "caditor 2026-12-06 recovery journal boot";
const ID_HEX_DIGITS: usize = 32;
const KEPT_MACHINE_ID: &str = "machine-id";
const RANDOM_WORDS: usize = 4;
#[cfg(any(test, feature = "test-support"))]
const PRETEND_NO_MACHINE_ID: &str = "CADITOR_PRETEND_NO_MACHINE_ID";

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct WriterRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JournalWriter {
    EndedHere,
    RunningHere,
    AnotherComputer,
    Unknown,
}

impl JournalWriter {
    pub fn is_ended_here(self) -> bool {
        self == Self::EndedHere
    }

    pub(crate) fn of(writer: Option<&WriterRecord>) -> Self {
        judge(
            writer,
            &WriterRecord::here(),
            std::process::id(),
            |process| !os::processes_known() || os::process_running(process),
        )
    }
}

impl WriterRecord {
    pub(crate) fn here() -> Self {
        #[cfg(test)]
        if let Some(writer) = tests::pretended() {
            return writer;
        }
        this_session().clone()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn another_computer() -> Self {
        let here = this_session();

        Self {
            machine: Some(app_specific(MACHINE_CONTEXT, "another computer")),
            boot: Some(app_specific(BOOT_CONTEXT, "another computer")),
            process: here.process,
        }
    }
}

fn this_session() -> &'static WriterRecord {
    static HERE: OnceLock<WriterRecord> = OnceLock::new();
    HERE.get_or_init(|| {
        let (machine_ids, kept_in) = machine_id_sources();

        session_from(machine_ids, os::boot_ids(), kept_in.as_deref())
    })
}

#[cfg(any(test, feature = "test-support"))]
fn machine_id_sources() -> (Vec<String>, Option<PathBuf>) {
    match std::env::var_os(PRETEND_NO_MACHINE_ID) {
        Some(kept_in) => (Vec::new(), Some(PathBuf::from(kept_in))),
        None => (os::machine_ids(), paths::state_dir()),
    }
}

#[cfg(not(any(test, feature = "test-support")))]
fn machine_id_sources() -> (Vec<String>, Option<PathBuf>) {
    (os::machine_ids(), paths::state_dir())
}

fn session_from(
    machine_ids: Vec<String>,
    boot_ids: Vec<String>,
    kept_in: Option<&Path>,
) -> WriterRecord {
    let machine = first_id(machine_ids).or_else(|| kept_in.and_then(kept_machine_id));

    WriterRecord {
        machine: machine.map(|id| app_specific(MACHINE_CONTEXT, &id)),
        boot: first_id(boot_ids).map(|id| app_specific(BOOT_CONTEXT, &id)),
        process: Some(std::process::id()),
    }
}

fn kept_machine_id(dir: &Path) -> Option<String> {
    let path = dir.join(KEPT_MACHINE_ID);

    if let Some(kept) = read_kept_id(&path) {
        return Some(kept);
    }

    let fresh = fresh_id();

    match keep_first(dir, &path, &fresh) {
        Ok(()) => {}

        Err(error) => {
            log::warn!("could not keep a machine id in {}: {error}", path.display());
            return None;
        }
    }
    read_kept_id(&path).or_else(|| match write_privately(&path, fresh.as_bytes()) {
        Ok(()) => Some(fresh),

        Err(error) => {
            log::warn!("could not replace {}: {error}", path.display());
            None
        }
    })
}

fn keep_first(dir: &Path, path: &Path, id: &str) -> io::Result<()> {
    fs::create_dir_all(dir)?;

    let temporary = dir.join(format!(".{KEPT_MACHINE_ID}.{}.{id}", std::process::id()));
    let mut file = os::private(OpenOptions::new().write(true).create_new(true)).open(&temporary)?;

    file.write_all(id.as_bytes())?;
    file.sync_all()?;
    drop(file);

    let linked = match fs::hard_link(&temporary, path) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(_) if !path.exists() => fs::rename(&temporary, path),
        linked => linked,
    };

    if let Err(error) = fs::remove_file(&temporary)
        && error.kind() != io::ErrorKind::NotFound
    {
        log::warn!("could not remove {}: {error}", temporary.display());
    }
    linked
}

fn read_kept_id(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let id = text.trim();

    (id.len() == ID_HEX_DIGITS && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| id.to_owned())
}

fn fresh_id() -> String {
    let mut hasher = blake3::Hasher::new();

    for _ in 0..RANDOM_WORDS {
        hasher.update(&RandomState::new().hash_one(0u8).to_le_bytes());
    }

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();

    hasher.update(&nanos.to_le_bytes());
    hasher.update(&std::process::id().to_le_bytes());

    let hex = hasher.finalize().to_hex();

    hex.get(..ID_HEX_DIGITS).unwrap_or(hex.as_str()).to_owned()
}

fn first_id(ids: Vec<String>) -> Option<String> {
    ids.iter()
        .map(|id| id.trim())
        .find(|id| !id.is_empty())
        .map(str::to_owned)
}

fn app_specific(context: &str, id: &str) -> String {
    let derived = blake3::Hash::from_bytes(blake3::derive_key(context, id.as_bytes()));
    let hex = derived.to_hex();

    hex.get(..ID_HEX_DIGITS).unwrap_or(hex.as_str()).to_owned()
}

fn judge(
    writer: Option<&WriterRecord>,
    here: &WriterRecord,
    ours: u32,
    running: impl Fn(u32) -> bool,
) -> JournalWriter {
    let Some(writer) = writer else {
        return JournalWriter::Unknown;
    };

    match (&writer.machine, &here.machine) {
        (Some(theirs), Some(mine)) if theirs == mine => {}
        (Some(_), Some(_)) => return JournalWriter::AnotherComputer,
        _ => return JournalWriter::Unknown,
    }

    if let (Some(theirs), Some(mine)) = (&writer.boot, &here.boot)
        && theirs != mine
    {
        return JournalWriter::EndedHere;
    }
    match writer.process {
        Some(process) if process == ours || !running(process) => JournalWriter::EndedHere,
        Some(_) | None => JournalWriter::RunningHere,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;

    use super::*;

    thread_local! {
        static PRETENDED: RefCell<Option<WriterRecord>> = const { RefCell::new(None) };
    }

    pub(super) fn pretended() -> Option<WriterRecord> {
        PRETENDED.with_borrow(Clone::clone)
    }

    pub(crate) fn writing_as<T>(writer: WriterRecord, work: impl FnOnce() -> T) -> T {
        let previous = PRETENDED.replace(Some(writer));
        let result = work();

        PRETENDED.set(previous);
        result
    }

    pub(crate) fn corpus_writer() -> WriterRecord {
        WriterRecord {
            machine: Some("0123456789abcdef0123456789abcdef".to_owned()),
            boot: Some("fedcba9876543210fedcba9876543210".to_owned()),
            process: Some(4242),
        }
    }

    fn record(machine: Option<&str>, boot: Option<&str>, process: Option<u32>) -> WriterRecord {
        WriterRecord {
            machine: machine.map(str::to_owned),
            boot: boot.map(str::to_owned),
            process,
        }
    }

    #[test]
    fn a_journal_is_this_computers_only_when_both_name_the_same_machine() {
        let here = record(Some("m"), Some("b"), Some(10));
        let running = |_| true;

        assert_eq!(judge(None, &here, 10, running), JournalWriter::Unknown);
        assert_eq!(
            judge(
                Some(&record(Some("n"), Some("b"), Some(10))),
                &here,
                10,
                running
            ),
            JournalWriter::AnotherComputer
        );
        assert_eq!(
            judge(Some(&record(None, Some("b"), Some(10))), &here, 10, running),
            JournalWriter::Unknown
        );
        assert_eq!(
            judge(
                Some(&record(Some("m"), Some("b"), Some(10))),
                &record(None, Some("b"), Some(10)),
                10,
                running
            ),
            JournalWriter::Unknown
        );
    }

    #[test]
    fn a_journal_of_this_boot_is_ended_only_once_its_process_is_gone() {
        let here = record(Some("m"), Some("b"), Some(10));
        let running = |process| process == 11;

        assert_eq!(
            judge(
                Some(&record(Some("m"), Some("a"), Some(11))),
                &here,
                10,
                running
            ),
            JournalWriter::EndedHere
        );
        assert_eq!(
            judge(
                Some(&record(Some("m"), Some("b"), Some(11))),
                &here,
                10,
                running
            ),
            JournalWriter::RunningHere
        );
        assert_eq!(
            judge(Some(&record(Some("m"), None, Some(11))), &here, 10, running),
            JournalWriter::RunningHere
        );
        assert_eq!(
            judge(
                Some(&record(Some("m"), Some("b"), Some(12))),
                &here,
                10,
                running
            ),
            JournalWriter::EndedHere
        );
        assert_eq!(
            judge(
                Some(&record(Some("m"), Some("b"), Some(10))),
                &here,
                10,
                |_| true
            ),
            JournalWriter::EndedHere
        );
        assert_eq!(
            judge(
                Some(&record(Some("m"), Some("b"), None)),
                &here,
                10,
                running
            ),
            JournalWriter::RunningHere
        );
    }

    #[test]
    fn without_an_os_machine_id_a_kept_random_one_makes_its_journals_its_own() {
        let dir = tempfile::TempDir::new().unwrap();
        let kept_in = dir.path().join("state");
        let boot = vec!["boot".to_owned()];

        let first = session_from(Vec::new(), boot.clone(), Some(&kept_in));
        let again = session_from(Vec::new(), boot.clone(), Some(&kept_in));
        let kept = fs::read_to_string(kept_in.join(KEPT_MACHINE_ID)).unwrap();

        assert!(first.machine.is_some());
        assert_eq!(again.machine, first.machine);
        assert_eq!(
            first.machine,
            Some(app_specific(MACHINE_CONTEXT, kept.trim()))
        );
        assert_ne!(first.machine.as_deref(), Some(kept.trim()));
        assert_eq!(
            judge(Some(&first), &again, 10, |_| false),
            JournalWriter::EndedHere
        );

        let elsewhere = session_from(Vec::new(), boot.clone(), Some(&dir.path().join("other")));

        assert_ne!(elsewhere.machine, first.machine);
        assert_eq!(
            judge(Some(&elsewhere), &first, 10, |_| false),
            JournalWriter::AnotherComputer
        );

        let os_id = session_from(vec!["4c4c4544".to_owned()], boot.clone(), Some(&kept_in));

        assert_eq!(
            os_id.machine,
            Some(app_specific(MACHINE_CONTEXT, "4c4c4544"))
        );

        fs::write(kept_in.join(KEPT_MACHINE_ID), "damaged").unwrap();

        let replaced = session_from(Vec::new(), boot.clone(), Some(&kept_in));

        assert!(replaced.machine.is_some());
        assert_ne!(replaced.machine, first.machine);
        assert_eq!(
            session_from(Vec::new(), boot.clone(), Some(&kept_in)).machine,
            replaced.machine
        );

        let blocked = dir.path().join("a file");

        fs::write(&blocked, "").unwrap();

        assert_eq!(
            session_from(Vec::new(), boot, Some(&blocked.join("state"))).machine,
            None
        );
        assert_eq!(
            judge(Some(&first), &WriterRecord::default(), 10, |_| false),
            JournalWriter::Unknown
        );
    }

    #[test]
    fn ids_are_app_specific_hashes_never_the_raw_ids() {
        let id = "4c4c4544004d3510804bc4c04f564d32";

        let machine = app_specific(MACHINE_CONTEXT, id);
        let boot = app_specific(BOOT_CONTEXT, id);

        assert_eq!(machine.len(), ID_HEX_DIGITS);
        assert_ne!(machine, id);
        assert_ne!(machine, boot);
        assert_eq!(app_specific(MACHINE_CONTEXT, id), machine);
        assert_eq!(
            first_id(vec!["  \n".to_owned(), format!("{id}\n")]).as_deref(),
            Some(id)
        );
    }
}
