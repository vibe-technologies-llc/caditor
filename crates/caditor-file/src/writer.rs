use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::os;

const MACHINE_CONTEXT: &str = "caditor 2026-12-06 recovery journal machine";
const BOOT_CONTEXT: &str = "caditor 2026-12-06 recovery journal boot";
const ID_HEX_DIGITS: usize = 32;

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
    HERE.get_or_init(|| WriterRecord {
        machine: first_id(os::machine_ids()).map(|id| app_specific(MACHINE_CONTEXT, &id)),
        boot: first_id(os::boot_ids()).map(|id| app_specific(BOOT_CONTEXT, &id)),
        process: Some(std::process::id()),
    })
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
