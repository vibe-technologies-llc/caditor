use std::time::{Duration, SystemTime, UNIX_EPOCH};

use caditor_document::{Document, Edit, Transaction};
use serde::{Deserialize, Serialize};

use super::{
    model::{
        self, EncodeExtras, FreshVersion, NotReadBack, Rewritten, decode, encode_keeping,
        encode_over, history, reads_back, save_bytes,
    },
    testing::{
        as_written_by_an_earlier_build, corrupt_chunk, decompressing_at_most, files_of_at_most,
        model_chunk_count, push_foreign, records_as_json, refusing_memory_after, sharing_from,
        with_slices_of,
    },
    value::{from_bytes, push_varint, to_bytes},
    *,
};
use crate::{
    format::FORMAT_VERSION,
    load::{LoadError, Loaded, VersionDigest},
    preview::{MAX_PREVIEW_BYTES, PNG_SIGNATURE, Preview, PreviewError, PreviewSlot},
};

fn listed_digest(bytes: &[u8], index: usize) -> VersionDigest {
    history(bytes)
        .versions
        .into_iter()
        .find(|version| version.index == index)
        .map_or_else(|| VersionDigest(String::new()), |version| version.digest)
}

fn load_version(bytes: &[u8], index: usize) -> Result<Loaded, LoadError> {
    model::load_version(bytes, index, &listed_digest(bytes, index))
}

fn with_version_kept(bytes: &[u8], index: usize, kept: bool) -> Result<Rewritten, KeepError> {
    model::with_version_kept(bytes, index, &listed_digest(bytes, index), kept)
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
enum Shape {
    Empty,
    Wrapped(i64),
    Pair(u8, String),
    Named { x: f64, tags: Vec<Option<bool>> },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
struct Holder {
    shapes: Vec<Shape>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    unit: (),
    bytes: Vec<u8>,
}

#[test]
fn every_serde_shape_round_trips_exactly() {
    let holder = Holder {
        shapes: vec![
            Shape::Empty,
            Shape::Wrapped(i64::MIN),
            Shape::Wrapped(-1),
            Shape::Wrapped(i64::MAX),
            Shape::Pair(255, "naïve “quotes”".to_owned()),
            Shape::Named {
                x: -0.0,
                tags: vec![Some(true), None, Some(false)],
            },
            Shape::Named {
                x: f64::MIN_POSITIVE / 3.0,
                tags: Vec::new(),
            },
        ],
        note: None,
        unit: (),
        bytes: vec![0, 1, 254, 255],
    };
    let bytes = to_bytes(&holder).unwrap();
    let back: Holder = from_bytes(&bytes).unwrap();

    assert_eq!(back, holder);

    let Shape::Named { x, .. } = back.shapes[5] else {
        panic!("expected a named shape");
    };

    assert!(x.is_sign_negative());

    let as_json: serde_json::Value = from_bytes(&bytes).unwrap();

    assert_eq!(as_json["shapes"][1]["Wrapped"], i64::MIN);
    assert_eq!(as_json["shapes"][0], "Empty");
}

#[test]
fn malformed_values_are_errors_not_panics() {
    let bytes = to_bytes(&vec![vec![1_u64, 2], vec![3]]).unwrap();

    for end in 0..bytes.len() {
        assert!(from_bytes::<Vec<Vec<u64>>>(&bytes[..end]).is_err());
    }

    let mut trailing = bytes.clone();

    trailing.push(0);

    assert!(from_bytes::<Vec<Vec<u64>>>(&trailing).is_err());
    assert!(
        from_bytes::<u64>(&[
            0x03, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f
        ])
        .is_err()
    );
    assert!(from_bytes::<String>(&[0x06, 0x02, 0xc3, 0x28]).is_err());
    assert!(from_bytes::<serde_json::Value>(&[0x3f]).is_err());

    let deep = vec![0x08; 10_000];

    assert!(from_bytes::<serde_json::Value>(&deep).is_err());
}

fn with_width(millimetres: u32) -> Document {
    let mut document = Document::default();

    let mut transaction = document.transaction("Width");
    let text = format!("{millimetres} mm");

    transaction.add_parameter("width", transaction.parse(&text).unwrap());
    document.apply(transaction.finish()).unwrap();
    document
}

fn edited(document: &Document, millimetres: u32) -> Document {
    let mut document = document.clone();

    let id = document.parameter_named("width").unwrap().id();
    let expression = document.parse(&format!("{millimetres} mm")).unwrap();

    document
        .apply(Transaction::single(
            "Edit width",
            Edit::SetParameterExpression { id, expression },
        ))
        .unwrap();
    document
}

const SAVE_SPACING: u64 = 3_600;

fn later(count: u32) -> SystemTime {
    at(1_000 + u64::from(count) * SAVE_SPACING)
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn saved_series(count: u32) -> (Vec<Document>, Vec<u8>) {
    saved_series_every(count, SAVE_SPACING)
}

fn saved_series_every(count: u32, spacing: u64) -> (Vec<Document>, Vec<u8>) {
    let first = with_width(10);
    let mut documents = vec![first.clone()];
    let mut bytes = save_bytes(&first, None, at(1_000), Some("First")).unwrap();

    for step in 1..count {
        let next = edited(documents.last().unwrap(), 10 + step);

        bytes = save_step(&next, &bytes, step, spacing);
        documents.push(next);
    }
    (documents, bytes)
}

fn save_step(document: &Document, previous: &[u8], step: u32, spacing: u64) -> Vec<u8> {
    let label = format!("Step {step}");
    let time = at(1_000 + u64::from(step) * spacing);
    save_bytes(document, Some(previous), time, Some(&label)).unwrap()
}

#[test]
fn a_version_is_loaded_only_while_its_index_still_holds_the_digest_it_was_listed_with() {
    let (documents, bytes) = saved_series(3);
    let listed = history(&bytes);
    let newer = edited(documents.last().unwrap(), 20);

    let resaved = save_step(&newer, &bytes, 3, SAVE_SPACING);
    let relisted = history(&resaved);

    let [newest, older] = [&listed.versions[0], &listed.versions[1]];
    let moved = relisted
        .versions
        .iter()
        .find(|version| version.digest == newest.digest)
        .unwrap();

    assert_ne!(relisted.versions[0].digest, newest.digest);
    assert_eq!(moved.index, 1);
    assert_eq!(
        model::load_version(&resaved, newest.index, &newest.digest),
        Err(LoadError::VersionsChanged)
    );
    assert_eq!(
        model::load_version(&resaved, older.index, &older.digest),
        Err(LoadError::VersionsChanged)
    );
    assert_eq!(
        model::load_version(&resaved, moved.index, &moved.digest)
            .unwrap()
            .document,
        documents[1]
    );
    assert_eq!(
        model::load_version(&bytes, newest.index, &newest.digest)
            .unwrap()
            .document,
        documents[1]
    );
    assert_eq!(
        model::with_version_kept(&resaved, newest.index, &newest.digest, true),
        Err(KeepError::VersionsChanged { index: 0 })
    );
    assert!(
        history(
            &model::with_version_kept(&resaved, moved.index, &moved.digest, true)
                .unwrap()
                .bytes
        )
        .versions[1]
            .kept
    );
}

#[test]
fn every_save_keeps_the_previous_state_as_a_version_that_loads_back_exactly() {
    let (documents, bytes) = saved_series(20);

    assert_eq!(decode(&bytes).unwrap().document, *documents.last().unwrap());

    let listed = history(&bytes);

    assert_eq!(
        listed
            .current
            .as_ref()
            .and_then(|state| state.label.as_deref()),
        Some("Step 19")
    );
    assert_eq!(listed.versions.len(), 19);

    for (index, version) in listed.versions.iter().enumerate() {
        assert!(version.available);
        assert_eq!(version.index, index);

        let expected = &documents[documents.len() - 2 - index];
        let loaded = load_version(&bytes, index).unwrap();

        assert!(loaded.issues.is_empty());
        assert_eq!(loaded.document, *expected);
        assert_eq!(
            version.state.saved_at,
            at(1_000 + (18 - index) as u64 * SAVE_SPACING)
        );
    }

    assert_eq!(listed.versions[18].state.label.as_deref(), Some("First"));
    assert!(matches!(
        load_version(&bytes, 19),
        Err(crate::LoadError::VersionsChanged)
    ));

    let (_, small) = saved_series(2);
    let per_version = (bytes.len() - small.len()) / 18;

    assert!(
        per_version < small.len() / 2,
        "{per_version} bytes per version"
    );
}

#[test]
fn saving_an_unchanged_model_adds_no_version() {
    let (documents, bytes) = saved_series(3);

    let again = save_bytes(
        documents.last().unwrap(),
        Some(&bytes),
        at(9_999),
        Some("Again"),
    )
    .unwrap();

    assert_eq!(history(&again), history(&bytes));
}

#[test]
fn a_damaged_part_loses_only_what_depends_on_it() {
    let (documents, bytes) = saved_series(12);
    let head_record = corrupt_chunk(&bytes, &MODEL_MAGIC, 1);
    let loaded = decode(&head_record).unwrap();

    assert_eq!(
        loaded.issues,
        ["A damaged part of the file was skipped; anything it held was left out."]
    );
    assert!(loaded.document.parameters().is_empty());

    let listed = history(&head_record);
    let available: Vec<bool> = listed
        .versions
        .iter()
        .map(|version| version.available)
        .collect();
    let keyframe = available.iter().position(|available| *available).unwrap();

    assert!(keyframe > 0 && keyframe < 8, "{available:?}");
    assert!(available[keyframe..].iter().all(|available| *available));
    assert_eq!(
        load_version(&head_record, keyframe).unwrap().document,
        documents[documents.len() - 2 - keyframe]
    );

    let resaved = save_bytes(&documents[0], Some(&head_record), later(12), None).unwrap();
    let after = history(&resaved);

    assert!(after.versions.iter().all(|version| version.available));
    assert_eq!(after.versions.len(), listed.versions.len() - keyframe);

    let middle = model_chunk_count(&bytes) / 2;
    let version_damage = corrupt_chunk(&bytes, &MODEL_MAGIC, middle);

    assert_eq!(
        decode(&version_damage).unwrap().document,
        *documents.last().unwrap()
    );
}

#[test]
fn files_that_are_not_models_are_refused() {
    assert_eq!(decode(b""), Err(crate::LoadError::Empty));
    assert_eq!(decode(b"\n "), Err(crate::LoadError::Empty));
    assert_eq!(
        decode(b"{\"format\":\"caditor\",\"version\":7}\n"),
        Err(crate::LoadError::NotAModel)
    );
    assert_eq!(decode(&MODEL_MAGIC[..5]), Err(crate::LoadError::NotAModel));
    assert_eq!(decode(&JOURNAL_MAGIC), Err(crate::LoadError::NotAModel));
}

#[test]
fn a_model_from_an_earlier_development_build_is_refused_in_words_never_salvaged() {
    let (_, current) = saved_series(3);
    let earlier =
        as_written_by_an_earlier_build(&current, &MODEL_MAGIC, &EARLIER_BUILD_MODEL_MAGIC, 3);
    let mut damaged_start = earlier.clone();

    damaged_start[1] ^= 0x55;

    let refused = decode(&earlier).unwrap_err();

    assert_eq!(refused, crate::LoadError::FromEarlierBuild);
    assert_eq!(
        refused.to_string(),
        "it was made by an early development build of caditor, whose files this version does \
         not open"
    );
    assert_eq!(decode(&damaged_start), Err(crate::LoadError::NotAModel));
    assert_eq!(history(&current).versions.len(), 2);
    assert_eq!(history(&earlier).versions.len(), 0);
    assert_eq!(
        load_version(&earlier, 0).map(|loaded| loaded.document),
        Err(crate::LoadError::NotAModel)
    );
}

#[test]
fn a_model_starts_with_its_magic_and_format_version_one() {
    let bytes = save_bytes(&with_width(10), None, at(1_000), None).unwrap();

    assert_eq!(bytes.get(..8), Some(MODEL_MAGIC.as_slice()));
    assert_eq!(bytes.get(8..12), Some(1_u32.to_le_bytes().as_slice()));
    assert_eq!(bytes.get(12..16), Some(SYNC.as_slice()));
    assert_eq!(FORMAT_VERSION, 1);
}

#[test]
fn the_packaged_mime_type_matches_models_by_magic_and_extension() {
    let mime = include_str!("../../../../packaging/caditor-mime.xml");
    let escaped: String = MODEL_MAGIC
        .iter()
        .map(|&byte| match byte {
            b'\r' => "\\r".to_owned(),
            b'\n' => "\\n".to_owned(),
            0x21..=0x7e => char::from(byte).to_string(),
            _ => format!("\\x{byte:02x}"),
        })
        .collect();

    assert!(mime.contains(&format!(
        "<match type=\"string\" offset=\"0\" value=\"{escaped}\"/>"
    )));
    assert!(mime.contains(&format!("<glob pattern=\"*.{}\"/>", crate::FILE_EXTENSION)));
}

#[test]
fn a_save_time_beyond_what_the_clock_holds_does_not_break_the_history() {
    let state = serde_json::json!({ "saved_at": u64::MAX, "digest": "" });
    let mut bytes = start_file(&MODEL_MAGIC, 1);

    push_packed(&mut bytes, ChunkKind::Head, &to_bytes(&state).unwrap()).unwrap();
    push_packed(
        &mut bytes,
        ChunkKind::VersionInfo,
        &to_bytes(&state).unwrap(),
    )
    .unwrap();
    push_packed(&mut bytes, ChunkKind::VersionData, b"old").unwrap();

    let listed = history(&bytes);

    assert_eq!(listed.current.unwrap().saved_at, UNIX_EPOCH);
    assert_eq!(listed.versions[0].state.saved_at, UNIX_EPOCH);
    assert_eq!(
        load_version(&bytes, 0).map(|loaded| loaded.document),
        Err(crate::LoadError::VersionUnavailable)
    );
}

#[test]
fn forged_chunk_headers_cannot_make_the_resync_scan_quadratic() {
    const FORGED: usize = 40_000;

    let mut bytes = start_file(&MODEL_MAGIC, 1);
    let body_length = FORGED * CHUNK_HEADER_LENGTH;

    for index in 0..FORGED {
        let remaining = body_length - (index + 1) * CHUNK_HEADER_LENGTH;

        bytes.extend_from_slice(&SYNC);
        bytes.extend_from_slice(&[ChunkKind::Record as u8, Codec::Stored as u8, 0, 0]);
        bytes.extend_from_slice(&u32::try_from(remaining).unwrap().to_le_bytes());
        bytes.extend_from_slice(&u32::try_from(remaining).unwrap().to_le_bytes());
        bytes.extend_from_slice(&[0; 8]);
    }

    let (container, scanned) = parse_scanned(&bytes, &MODEL_MAGIC).unwrap();

    assert!(
        scanned <= bytes.len() * (HASHING_ALLOWANCE + 1),
        "{scanned} bytes scanned of {}",
        bytes.len()
    );
    assert_eq!(container.chunks().count(), 0);
    assert_eq!(damaged(&container.pieces), 1);
}

#[test]
fn a_model_cut_between_chunks_is_reported_as_incomplete() {
    let mut document = with_width(10);

    let mut transaction = document.transaction("More");

    transaction.add_parameter("depth", transaction.parse("5 mm").unwrap());
    document.apply(transaction.finish()).unwrap();

    let bytes = save_bytes(&document, None, at(1_000), None).unwrap();

    assert_eq!(decode(&bytes).unwrap().issues, Vec::<String>::new());

    let container = parse(&bytes, &MODEL_MAGIC).unwrap();
    let Piece::Chunk(last) = container.pieces[container.pieces.len() - 2] else {
        panic!("the record is whole");
    };
    let cut = last.whole.as_ptr() as usize - bytes.as_ptr() as usize;
    let loaded = decode(&bytes[..cut]).unwrap();

    assert!(loaded.document.parameter_named("width").is_some());
    assert!(loaded.document.parameter_named("depth").is_none());
    assert_eq!(loaded.issues.len(), 1);
    assert!(loaded.issues[0].starts_with("The file ends early"));
}

fn check_listed_versions(bytes: &[u8], documents: &[Document]) -> History {
    let listed = history(bytes);

    for version in listed.versions.iter().filter(|version| version.available) {
        let step = match version.state.label.as_deref() {
            Some("First") => 0,
            Some(label) => label.strip_prefix("Step ").unwrap().parse().unwrap(),
            None => panic!("every save in the series has a label"),
        };

        assert_eq!(
            load_version(bytes, version.index).unwrap().document,
            documents[step],
            "{:?}",
            version.state.label
        );
    }
    listed
}

#[test]
fn a_damaged_version_info_is_never_paired_with_another_versions_data() {
    let (documents, bytes) = saved_series(6);
    let first_info = 3;

    let lost_info = corrupt_chunk(&bytes, &MODEL_MAGIC, first_info + 2);
    let listed = check_listed_versions(&lost_info, &documents);

    assert_eq!(listed.versions.len(), 4);
    assert!(listed.versions.iter().all(|version| version.available));

    let resaved = save_bytes(&documents[0], Some(&lost_info), later(6), None).unwrap();
    let after = check_listed_versions(&resaved, &documents);

    assert_eq!(after.versions.len(), 5);
    assert!(after.versions.iter().all(|version| version.available));

    let lost_data_and_next_info = corrupt_chunk(
        &corrupt_chunk(&bytes, &MODEL_MAGIC, first_info + 2),
        &MODEL_MAGIC,
        first_info + 1,
    );
    let listed = check_listed_versions(&lost_data_and_next_info, &documents);
    let labels: Vec<_> = listed
        .versions
        .iter()
        .map(|version| version.state.label.as_deref().unwrap())
        .collect();

    assert_eq!(labels, ["Step 2", "Step 1", "First"]);

    let resaved = save_bytes(
        &documents[0],
        Some(&lost_data_and_next_info),
        later(6),
        None,
    )
    .unwrap();

    check_listed_versions(&resaved, &documents);
}

#[test]
fn an_unchanged_record_is_written_back_as_stored_with_fields_this_version_does_not_know() {
    let document = with_width(10);
    let bytes = save_bytes(&document, None, at(1_000), None).unwrap();
    let mut records = records_as_json(&bytes);

    records[0] = records[0].replace(
        "\"name\":\"width\"",
        "\"name\":\"width\",\"tolerance\":\"future\"",
    );

    let future = super::testing::current_model_from_json(&records);
    let loaded = decode(&future).unwrap();

    assert_eq!(loaded.issues, Vec::<String>::new());

    let mut grown = loaded.document.clone();

    let mut transaction = grown.transaction("More");

    transaction.add_parameter("depth", transaction.parse("5 mm").unwrap());
    grown.apply(transaction.finish()).unwrap();

    let resaved = save_bytes(&grown, Some(&future), at(2_000), None).unwrap();
    let kept = records_as_json(&resaved);

    assert!(kept[0].contains("\"tolerance\":\"future\""), "{kept:?}");

    let stored = parse(&future, &MODEL_MAGIC).unwrap();
    let Piece::Chunk(first) = stored.pieces[1] else {
        panic!("the record is whole");
    };

    assert!(
        resaved
            .windows(first.whole.len())
            .any(|window| window == first.whole)
    );
    assert_eq!(decode(&resaved).unwrap().document, grown);

    let edited = edited(&grown, 20);
    let rewritten = save_bytes(&edited, Some(&resaved), at(3_000), None).unwrap();

    assert!(!records_as_json(&rewritten)[0].contains("tolerance"));
    assert_eq!(decode(&rewritten).unwrap().document, edited);
    assert_eq!(load_version(&rewritten, 0).unwrap().document, grown);
}

#[test]
fn unknown_chunks_are_kept_unless_they_must_be_understood() {
    let document = with_width(10);
    let mut bytes = save_bytes(&document, None, at(1_000), None).unwrap();

    push_foreign(&mut bytes, 200, 0, b"optional");

    let loaded = decode(&bytes).unwrap();

    assert_eq!(loaded.issues, Vec::<String>::new());

    let resaved = save_bytes(&edited(&document, 20), Some(&bytes), at(2_000), None).unwrap();

    assert!(resaved.windows(8).any(|window| window == b"optional"));

    push_foreign(&mut bytes, 201, MUST_UNDERSTAND, b"required");

    let loaded = decode(&bytes).unwrap();

    assert_eq!(loaded.issues.len(), 1);
    assert!(loaded.issues[0].contains("a newer version of caditor needs"));
    assert_eq!(loaded.document, document);

    let resaved = save_bytes(&loaded.document, Some(&bytes), at(2_000), None).unwrap();

    assert!(resaved.windows(8).any(|window| window == b"optional"));
    assert!(!resaved.windows(8).any(|window| window == b"required"));
}

fn scrambled(length: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_le_bytes()[0]
        })
        .collect()
}

fn raw_chunk_count(bytes: &[u8]) -> usize {
    bytes
        .windows(SYNC.len())
        .filter(|window| *window == SYNC)
        .count()
}

#[test]
fn content_longer_than_a_chunk_holds_continues_in_the_next_ones() {
    let noise = scrambled(1_000);
    let repetitive = b"width = 10 mm; ".repeat(100);
    let mut bytes = start_file(&MODEL_MAGIC, 1);

    with_slices_of(64, || {
        push_packed(&mut bytes, ChunkKind::Record, &noise).unwrap();
        push_packed_after(&mut bytes, ChunkKind::VersionData, &repetitive, &noise).unwrap();
        push_packed(&mut bytes, ChunkKind::Record, b"").unwrap();
    });

    assert_eq!(raw_chunk_count(&bytes), 16 + 24 + 1);

    let container = parse(&bytes, &MODEL_MAGIC).unwrap();
    let chunks: Vec<Chunk<'_>> = container.chunks().collect();

    assert_eq!(container.pieces.len(), 3);
    assert_eq!(chunks[0].content_length(), noise.len());
    assert_eq!(chunks[0].unpack(None).unwrap(), noise);
    assert_eq!(chunks[1].codec, Some(Codec::ZstdAfterNewer));
    assert_eq!(chunks[1].unpack(Some(&noise)).unwrap(), repetitive);
    assert_eq!(chunks[2].unpack(None).unwrap(), b"");

    let middle_part = start_of(&bytes, &chunks[0]) + 5 * (CHUNK_HEADER_LENGTH + 64);
    let last_part = start_of(&bytes, &chunks[1]) - 1;
    let mut damaged = bytes.clone();

    damaged[middle_part] ^= 0x55;

    let container = parse(&damaged, &MODEL_MAGIC).unwrap();

    assert_eq!(container.pieces[0], Piece::Damaged);

    let chunks: Vec<Chunk<'_>> = container.chunks().collect();

    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].unpack(Some(&noise)).unwrap(), repetitive);

    let cut = parse(&bytes[..last_part], &MODEL_MAGIC).unwrap();

    assert_eq!(cut.pieces, [Piece::Damaged]);
}

fn start_of(bytes: &[u8], chunk: &Chunk<'_>) -> usize {
    chunk.whole.as_ptr() as usize - bytes.as_ptr() as usize
}

#[test]
fn a_continued_chunk_followed_by_another_kind_is_damaged_and_the_other_kept() {
    let mut bytes = start_file(&MODEL_MAGIC, 1);

    with_slices_of(4, || {
        push_packed(&mut bytes, ChunkKind::Record, b"12345678").unwrap();
    });

    let second_part = raw_positions(&bytes)[1];

    bytes.truncate(second_part);
    push_packed(&mut bytes, ChunkKind::Head, b"head").unwrap();

    let container = parse(&bytes, &MODEL_MAGIC).unwrap();

    assert_eq!(container.pieces.len(), 2);
    assert_eq!(container.pieces[0], Piece::Damaged);

    let head = container.chunks().next().unwrap();

    assert_eq!(head.kind, Some(ChunkKind::Head));
    assert_eq!(head.unpack(None).unwrap(), b"head");
}

fn raw_positions(bytes: &[u8]) -> Vec<usize> {
    bytes
        .windows(SYNC.len())
        .enumerate()
        .filter(|(_, window)| *window == SYNC)
        .map(|(position, _)| position)
        .collect()
}

#[test]
fn a_model_larger_than_a_chunk_keeps_saving_its_history() {
    with_slices_of(40, || {
        let (documents, bytes) = saved_series(12);

        assert!(raw_chunk_count(&bytes) > model_chunk_count(&bytes));
        assert_eq!(decode(&bytes).unwrap().issues, Vec::<String>::new());
        assert_eq!(decode(&bytes).unwrap().document, *documents.last().unwrap());

        let listed = check_listed_versions(&bytes, &documents);

        assert_eq!(listed.versions.len(), 11);
        assert!(listed.versions.iter().all(|version| version.available));

        let container = parse(&bytes, &MODEL_MAGIC).unwrap();
        let data = container
            .pieces
            .iter()
            .enumerate()
            .filter(|(_, piece)| {
                matches!(piece, Piece::Chunk(chunk) if chunk.kind == Some(ChunkKind::VersionData))
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        let damaged = corrupt_chunk(&bytes, &MODEL_MAGIC, data[2]);

        assert_eq!(
            decode(&damaged).unwrap().document,
            *documents.last().unwrap()
        );

        let listed = check_listed_versions(&damaged, &documents);

        assert_eq!(listed.versions.len(), 10);
        assert!(listed.versions.iter().any(|version| version.available));
    });
}

fn longest_delta_run(bytes: &[u8]) -> usize {
    let container = parse(bytes, &MODEL_MAGIC).unwrap();
    let mut longest = 0;
    let mut run = 0;

    for chunk in container.chunks() {
        match (chunk.kind, chunk.codec) {
            (Some(ChunkKind::VersionData), Some(Codec::ZstdAfterNewer)) => {
                run += 1;
                longest = longest.max(run);
            }

            (Some(ChunkKind::VersionData), _) => run = 0,
            _ => {}
        }
    }
    longest
}

#[test]
fn older_versions_thin_out_and_every_kept_one_loads_back_exactly() {
    const TEN_MINUTES: u64 = 600;

    let (documents, bytes) = saved_series_every(60, TEN_MINUTES);

    let listed = check_listed_versions(&bytes, &documents);

    assert!(
        (10 + 8..=10 + 10).contains(&listed.versions.len()),
        "{}",
        listed.versions.len()
    );
    assert!(listed.versions.iter().all(|version| version.available));
    assert!(longest_delta_run(&bytes) < 8);
    assert_eq!(decode(&bytes).unwrap().document, documents[59]);
}

#[test]
fn thinning_across_weeks_keeps_whole_versions_often_enough() {
    const SIX_HOURS: u64 = 6 * 3_600;

    let (documents, bytes) = saved_series_every(240, SIX_HOURS);

    let listed = check_listed_versions(&bytes, &documents);

    assert!(listed.versions.iter().all(|version| version.available));
    assert!(listed.versions.len() < 60, "{}", listed.versions.len());
    assert!(longest_delta_run(&bytes) < 8);

    let oldest = listed.versions.last().unwrap();

    assert!(oldest.state.saved_at <= at(1_000 + 30 * 24 * 3_600));
}

#[test]
fn thinning_never_passes_off_a_damaged_version_as_another() {
    const HALF_HOUR: u64 = 1_800;

    let (mut documents, bytes) = saved_series_every(30, HALF_HOUR);
    let container = parse(&bytes, &MODEL_MAGIC).unwrap();
    let data: Vec<usize> = container
        .pieces
        .iter()
        .enumerate()
        .filter(|(_, piece)| {
            matches!(piece, Piece::Chunk(chunk) if chunk.kind == Some(ChunkKind::VersionData))
        })
        .map(|(index, _)| index)
        .collect();

    let mut bytes = corrupt_chunk(&bytes, &MODEL_MAGIC, data[12]);

    for step in 30..60 {
        let next = edited(documents.last().unwrap(), 10 + step);

        bytes = save_step(&next, &bytes, step, HALF_HOUR);
        documents.push(next);
        check_listed_versions(&bytes, &documents);
    }

    assert!(longest_delta_run(&bytes) < 8);
}

fn snapshot_size(bytes: &[u8]) -> usize {
    parse(bytes, &MODEL_MAGIC)
        .unwrap()
        .chunks()
        .filter(|chunk| chunk.kind == Some(ChunkKind::Record))
        .map(|chunk| {
            let mut length = Vec::new();

            push_varint(&mut length, chunk.content_length() as u64);
            length.len() + chunk.content_length()
        })
        .sum()
}

fn versions_stored_as_deltas(bytes: &[u8]) -> Vec<bool> {
    parse(bytes, &MODEL_MAGIC)
        .unwrap()
        .chunks()
        .filter(|chunk| chunk.kind == Some(ChunkKind::VersionData))
        .map(|chunk| chunk.codec == Some(Codec::ZstdAfterNewer))
        .collect()
}

#[test]
fn the_replaced_version_is_a_delta_exactly_while_it_fits_the_budget_beside_the_new_model() {
    let (documents, bytes) = saved_series(2);
    let next = edited(&documents[1], 40);
    let alone = save_bytes(&next, None, later(2), None).unwrap();

    let pair = snapshot_size(&bytes) + snapshot_size(&alone);

    let unbounded = encode_over(&next, Some(&bytes), later(2), Some("Step 2")).unwrap();
    let over_budget = decompressing_at_most(pair - 1, || {
        reads_back(
            &unbounded.bytes,
            &unbounded.digest,
            &unbounded.fresh_versions,
        )
    });

    assert_eq!(over_budget, Err(NotReadBack::Version { index: 0 }));

    for (budget, delta) in [(pair, true), (pair - 1, false)] {
        decompressing_at_most(budget, || {
            let encoded = encode_over(&next, Some(&bytes), later(2), Some("Step 2")).unwrap();

            assert_eq!(
                reads_back(&encoded.bytes, &encoded.digest, &encoded.fresh_versions),
                Ok(())
            );
            assert_eq!(
                versions_stored_as_deltas(&encoded.bytes).first(),
                Some(&delta)
            );
            assert_eq!(
                load_version(&encoded.bytes, 0).unwrap().document,
                documents[1]
            );
        });
    }
}

#[test]
fn a_model_over_half_the_budget_saves_again_and_restores_every_version() {
    let (_, sample) = saved_series(2);
    let budget = snapshot_size(&sample) * 3 / 2;

    decompressing_at_most(budget, || {
        let first = with_width(10);
        let mut documents = vec![first.clone()];
        let mut bytes = save_bytes(&first, None, later(0), Some("First")).unwrap();

        for step in 1..12 {
            let next = edited(documents.last().unwrap(), 10 + step);
            let label = format!("Step {step}");

            let encoded = encode_over(&next, Some(&bytes), later(step), Some(&label)).unwrap();

            assert_eq!(
                reads_back(&encoded.bytes, &encoded.digest, &encoded.fresh_versions),
                Ok(())
            );

            bytes = encoded.bytes;
            documents.push(next);
        }

        let listed = check_listed_versions(&bytes, &documents);

        assert_eq!(listed.versions.len(), 11);
        assert!(listed.versions.iter().all(|version| version.available));
        assert_eq!(longest_delta_run(&bytes), 0);
        assert_eq!(decode(&bytes).unwrap().document, documents[11]);
    });
}

#[test]
fn a_version_stored_whole_restores_without_unpacking_the_model_beside_it() {
    let (documents, bytes) = saved_series(9);
    let budget = snapshot_size(&bytes) * 3 / 2;

    assert_eq!(versions_stored_as_deltas(&bytes).first(), Some(&false));

    decompressing_at_most(budget, || {
        let listed = history(&bytes);

        assert!(
            listed
                .versions
                .first()
                .is_some_and(|version| version.available)
        );
        assert_eq!(load_version(&bytes, 0).unwrap().document, documents[7]);
    });
}

#[test]
fn listing_a_long_history_bounds_memory_per_version_not_in_total() {
    let (documents, bytes) = saved_series(20);
    let size = snapshot_size(&bytes);

    decompressing_at_most(3 * size, || {
        let listed = check_listed_versions(&bytes, &documents);

        assert_eq!(listed.versions.len(), 19);
        assert!(listed.versions.iter().all(|version| version.available));
    });
}

#[test]
fn listing_an_undamaged_history_decodes_none_of_its_versions() {
    let (documents, bytes) = saved_series(20);
    let size = snapshot_size(&bytes);

    let listed = decompressing_at_most(size, || history(&bytes));

    assert_eq!(listed.versions.len(), 19);
    assert!(listed.versions.iter().all(|version| version.available));
    assert_eq!(check_listed_versions(&bytes, &documents), listed);
}

#[test]
fn a_version_that_cannot_be_rewritten_keeps_the_newer_ones_it_is_stored_against() {
    const TEN_MINUTES: u64 = 600;

    let (_, sample) = saved_series(2);
    let size = snapshot_size(&sample);

    let (documents, starved) =
        decompressing_at_most(3 * size, || saved_series_every(60, TEN_MINUTES));
    let (_, unstarved) = saved_series_every(60, TEN_MINUTES);

    let listed = check_listed_versions(&starved, &documents);

    assert!(listed.versions.iter().all(|version| version.available));
    assert!(listed.versions.len() > history(&unstarved).versions.len());
    assert_eq!(decode(&starved).unwrap().document, documents[59]);
}

#[test]
fn a_history_too_large_for_the_file_drops_its_oldest_versions_and_says_how_many() {
    let (mut documents, bytes) = saved_series(20);
    let next = edited(documents.last().unwrap(), 50);

    documents.push(next.clone());

    let largest = bytes.len();

    let encoded = files_of_at_most(largest, || {
        encode_over(&next, Some(&bytes), later(20), Some("Step 20")).unwrap()
    });
    let listed = check_listed_versions(&encoded.bytes, &documents);
    let newest: Vec<_> = listed
        .versions
        .iter()
        .map(|version| version.state.label.clone().unwrap())
        .collect();

    assert!(encoded.bytes.len() <= largest / 4 * 3);
    assert!(encoded.dropped_for_size > 0);
    assert_eq!(listed.versions.len() + encoded.dropped_for_size, 20);
    assert!(listed.versions.iter().all(|version| version.available));
    assert_eq!(newest.first().map(String::as_str), Some("Step 19"));
    assert_eq!(decode(&encoded.bytes).unwrap().document, next);
}

#[test]
fn a_history_that_fits_drops_nothing_for_size() {
    let (documents, bytes) = saved_series(5);
    let next = edited(documents.last().unwrap(), 50);

    let encoded = encode_over(&next, Some(&bytes), later(5), Some("Step 5")).unwrap();

    assert_eq!(encoded.dropped_for_size, 0);
    assert_eq!(history(&encoded.bytes).versions.len(), 5);
}

#[test]
fn a_model_larger_than_a_file_can_hold_is_refused() {
    let document = with_width(10);

    let refused = files_of_at_most(64, || encode_over(&document, None, at(1_000), None));

    assert!(matches!(
        refused,
        Err(EncodeError::ModelTooLarge { largest: 64, .. })
    ));
}

#[test]
fn a_model_whose_records_cannot_be_read_back_is_refused_before_writing() {
    let document = with_width(10);

    let refused = decompressing_at_most(16, || encode_over(&document, None, at(1_000), None));

    assert!(matches!(
        refused,
        Err(EncodeError::ModelTooLarge { largest: 16, .. })
    ));
}

fn bulky() -> Document {
    let mut document = with_width(10);

    let mut transaction = document.transaction("Bulk");
    let mut state = 0x9e37_79b9_u64;

    for index in 0..400 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);

        let text = format!("{}.{} mm", state >> 44, (state >> 20) & 0xffff);

        transaction.add_parameter(format!("extra{index}"), transaction.parse(&text).unwrap());
    }

    document.apply(transaction.finish()).unwrap();
    document
}

fn padding_chunks(bytes: &[u8]) -> usize {
    parse(bytes, &MODEL_MAGIC)
        .unwrap()
        .chunks()
        .filter(|chunk| chunk.kind == Some(ChunkKind::Padding))
        .count()
}

#[test]
fn unchanged_versions_are_placed_where_the_previous_file_can_share_them() {
    const TEN_MINUTES: u64 = 600;

    sharing_from(1, || {
        let mut documents = vec![bulky()];

        let mut bytes = save_bytes(&documents[0], None, at(1_000), Some("First")).unwrap();
        let mut shared = 0;

        for step in 1..60 {
            let next = edited(documents.last().unwrap(), 10 + step);
            let label = format!("Step {step}");
            let time = at(1_000 + u64::from(step) * TEN_MINUTES);

            let encoded = encode_over(&next, Some(&bytes), time, Some(&label)).unwrap();

            for range in &encoded.shared {
                assert_eq!(range.at % 4096, 0);
                assert_eq!(range.from % 4096, 0);
                assert!(range.length % 4096 == 0 || range.from + range.length == bytes.len());
                assert_eq!(
                    encoded.bytes[range.at..range.at + range.length],
                    bytes[range.from..range.from + range.length]
                );
            }

            shared += encoded
                .shared
                .iter()
                .map(|range| range.length)
                .sum::<usize>();
            bytes = encoded.bytes;
            documents.push(next);

            assert_eq!(decode(&bytes).unwrap().issues, Vec::<String>::new());
        }

        assert_eq!(decode(&bytes).unwrap().document, documents[59]);

        let listed = check_listed_versions(&bytes, &documents);

        assert!(listed.versions.iter().all(|version| version.available));
        assert!(longest_delta_run(&bytes) < 8);
        assert!(shared > 40 * 4096, "{shared} bytes shared");
        assert!(
            padding_chunks(&bytes) < listed.versions.len(),
            "{} padding chunks for {} versions",
            padding_chunks(&bytes),
            listed.versions.len()
        );
    });
}

#[test]
fn small_histories_are_written_without_padding() {
    let (documents, bytes) = saved_series(20);

    assert_eq!(padding_chunks(&bytes), 0);

    let encoded = encode_over(documents.last().unwrap(), Some(&bytes), later(30), None).unwrap();

    assert!(encoded.shared.is_empty());
}

#[test]
fn padding_is_neither_a_version_nor_something_from_a_newer_version() {
    sharing_from(1, || {
        let (documents, bytes) = saved_series(12);

        assert!(padding_chunks(&bytes) > 0);

        let loaded = decode(&bytes).unwrap();

        assert_eq!(loaded.issues, Vec::<String>::new());
        assert_eq!(loaded.document, documents[11]);

        let listed = check_listed_versions(&bytes, &documents);

        assert_eq!(listed.versions.len(), 11);
        assert!(listed.versions.iter().all(|version| version.available));
    });

    let (documents, bytes) = sharing_from(1, || saved_series(12));

    let resaved = save_bytes(&documents[11], Some(&bytes), later(20), None).unwrap();

    assert_eq!(padding_chunks(&resaved), 0);
    assert_eq!(history(&resaved), history(&bytes));
}

#[test]
fn a_save_reads_back_only_when_every_record_matches_its_head() {
    let document = with_width(10);
    let encoded = encode_over(&document, None, at(1_000), None).unwrap();
    let previous = encoded.bytes.clone();

    let resaved = encode_over(&edited(&document, 20), Some(&previous), at(2_000), None).unwrap();

    let damaged_record = corrupt_chunk(&encoded.bytes, &MODEL_MAGIC, 1);
    let cut_short = &encoded.bytes[..encoded.bytes.len() / 2];

    let fresh = resaved.fresh_versions.as_slice();

    assert!(encoded.fresh_versions.is_empty());
    assert_eq!(
        fresh
            .iter()
            .map(|version| version.index)
            .collect::<Vec<_>>(),
        [0]
    );
    assert_eq!(reads_back(&encoded.bytes, &encoded.digest, &[]), Ok(()));
    assert_eq!(reads_back(&resaved.bytes, &resaved.digest, fresh), Ok(()));
    assert_eq!(
        reads_back(&encoded.bytes, &resaved.digest, &[]),
        Err(NotReadBack::Model)
    );
    assert_eq!(
        reads_back(&damaged_record, &encoded.digest, &[]),
        Err(NotReadBack::Model)
    );
    assert_eq!(
        reads_back(cut_short, &encoded.digest, &[]),
        Err(NotReadBack::Model)
    );
    assert_eq!(
        reads_back(b"not a model", &encoded.digest, &[]),
        Err(NotReadBack::Model)
    );
    assert_eq!(
        reads_back(&encoded.bytes, &encoded.digest, fresh),
        Err(NotReadBack::Version { index: 0 })
    );
}

fn with_version_data_replaced(bytes: &[u8], index: usize, content: &[u8]) -> Vec<u8> {
    let container = parse(bytes, &MODEL_MAGIC).unwrap();
    let mut replaced = start_file(&MODEL_MAGIC, container.version);
    let mut versions = 0;

    for chunk in container.chunks() {
        if chunk.kind != Some(ChunkKind::VersionData) {
            replaced.extend_from_slice(chunk.whole);
            continue;
        }

        if versions == index {
            push_packed(&mut replaced, ChunkKind::VersionData, content).unwrap();
        } else {
            replaced.extend_from_slice(chunk.whole);
        }

        versions += 1;
    }
    replaced
}

fn first_save_rewriting_a_delta() -> (Encoded, FreshVersion) {
    const TEN_MINUTES: u64 = 600;

    let (documents, mut bytes) = saved_series_every(2, TEN_MINUTES);
    let mut document = documents.last().unwrap().clone();

    for step in 2..60 {
        document = edited(&document, 10 + step);

        let time = at(1_000 + u64::from(step) * TEN_MINUTES);
        let encoded = encode_over(&document, Some(&bytes), time, None).unwrap();
        let rewritten = encoded
            .fresh_versions
            .iter()
            .find(|version| version.index > 0)
            .cloned();

        if let Some(rewritten) = rewritten {
            return (encoded, rewritten);
        }

        bytes = encoded.bytes;
    }

    panic!("thinning rewrote no delta in an hour of saves");
}

#[test]
fn a_delta_rewritten_by_thinning_reads_back_only_when_it_rebuilds_to_what_was_compressed() {
    let (encoded, rewritten) = first_save_rewriting_a_delta();

    let replaced = with_version_data_replaced(&encoded.bytes, rewritten.index, b"another state");

    assert_eq!(
        reads_back(&encoded.bytes, &encoded.digest, &encoded.fresh_versions),
        Ok(())
    );
    assert_eq!(reads_back(&replaced, &encoded.digest, &[]), Ok(()));
    assert_eq!(
        reads_back(&replaced, &encoded.digest, &encoded.fresh_versions),
        Err(NotReadBack::Version {
            index: rewritten.index
        })
    );
}

#[test]
fn records_beside_a_damaged_one_are_still_written_back_as_stored() {
    let mut document = with_width(10);

    let mut transaction = document.transaction("Depth");

    transaction.add_parameter("depth", transaction.parse("5 mm").unwrap());
    document.apply(transaction.finish()).unwrap();

    let bytes = save_bytes(&document, None, at(1_000), None).unwrap();
    let damaged = corrupt_chunk(&bytes, &MODEL_MAGIC, 1);
    let loaded = decode(&damaged).unwrap().document;
    let stored = parse(&damaged, &MODEL_MAGIC).unwrap();
    let Piece::Chunk(depth) = stored.pieces[2] else {
        panic!("the depth record is whole");
    };

    let resaved = encode_over(&loaded, Some(&damaged), at(2_000), None).unwrap();

    assert!(resaved.previous_damaged);
    assert!(
        resaved
            .bytes
            .windows(depth.whole.len())
            .any(|window| window == depth.whole)
    );
    assert_eq!(
        reads_back(&resaved.bytes, &resaved.digest, &resaved.fresh_versions),
        Ok(())
    );
    assert_eq!(decode(&resaved.bytes).unwrap().document, loaded);
    assert!(history(&resaved.bytes).versions.is_empty());
}

fn listed_after(bytes: &[u8], label: &str) -> usize {
    history(bytes)
        .versions
        .iter()
        .find(|version| version.state.label.as_deref() == Some(label))
        .map(|version| version.index)
        .unwrap()
}

fn info_chunks(bytes: &[u8]) -> Vec<Vec<u8>> {
    parse(bytes, &MODEL_MAGIC)
        .unwrap()
        .pieces
        .iter()
        .filter_map(|piece| match piece {
            Piece::Chunk(chunk) if chunk.kind == Some(ChunkKind::VersionInfo) => {
                chunk.unpack(None).ok()
            }

            _ => None,
        })
        .collect()
}

fn info_contents(bytes: &[u8]) -> Vec<serde_json::Value> {
    info_chunks(bytes)
        .iter()
        .map(|content| from_bytes(content).unwrap())
        .collect()
}

fn with_info_field(bytes: &[u8], position: usize, name: &str, field: serde_json::Value) -> Vec<u8> {
    let container = parse(bytes, &MODEL_MAGIC).unwrap();
    let mut rewritten = start_file(&MODEL_MAGIC, container.version);
    let mut infos = 0;

    for piece in &container.pieces {
        let Piece::Chunk(chunk) = piece else {
            continue;
        };

        if chunk.kind == Some(ChunkKind::VersionInfo) {
            infos += 1;

            if infos - 1 == position {
                let mut fields: serde_json::Map<String, serde_json::Value> =
                    from_bytes(&chunk.unpack(None).unwrap()).unwrap();

                fields.insert(name.to_owned(), field.clone());
                push_packed(
                    &mut rewritten,
                    ChunkKind::VersionInfo,
                    &to_bytes(&fields).unwrap(),
                )
                .unwrap();
                continue;
            }
        }

        rewritten.extend_from_slice(chunk.whole);
    }
    rewritten
}

#[test]
fn versions_of_files_that_never_had_a_kept_flag_read_as_not_kept() {
    let (_, bytes) = saved_series(6);

    assert!(history(&bytes).versions.iter().all(|version| !version.kept));
    assert!(
        info_contents(&bytes)
            .iter()
            .all(|info| info.get("kept").is_none())
    );
}

#[test]
fn marking_a_version_kept_changes_only_that_version_and_round_trips() {
    let (documents, bytes) = saved_series(8);
    let before = history(&bytes);
    let index = listed_after(&bytes, "First");

    let marked = with_version_kept(&bytes, index, true).unwrap();

    assert_eq!(reads_back(&marked.bytes, &marked.digest, &[]), Ok(()));
    assert_eq!(Some(marked.digest.clone()), head_digest(&bytes));

    let after = history(&marked.bytes);

    assert_eq!(after.current, before.current);
    assert_eq!(after.versions.len(), before.versions.len());

    for (earlier, later) in before.versions.iter().zip(&after.versions) {
        assert_eq!(later.kept, later.index == index);
        assert_eq!(later.state, earlier.state);
        assert_eq!(later.available, earlier.available);
    }

    check_listed_versions(&marked.bytes, &documents);

    assert_eq!(
        decode(&marked.bytes).unwrap().document,
        *documents.last().unwrap()
    );

    let resaved = save_bytes(
        &edited(documents.last().unwrap(), 99),
        Some(&marked.bytes),
        later(20),
        Some("Later"),
    )
    .unwrap();

    assert!(history(&resaved).versions[listed_after(&resaved, "First")].kept);

    let unmarked = with_version_kept(&marked.bytes, index, false).unwrap();

    assert_eq!(history(&unmarked.bytes), before);
    assert!(
        info_contents(&unmarked.bytes)
            .iter()
            .all(|info| info.get("kept").is_none())
    );
}

fn saved_on(
    documents: &mut Vec<Document>,
    mut bytes: Vec<u8>,
    steps: std::ops::Range<u32>,
    spacing: u64,
) -> Vec<u8> {
    for step in steps {
        let next = edited(documents.last().unwrap(), 10 + step);

        bytes = save_step(&next, &bytes, step, spacing);
        documents.push(next);
    }
    bytes
}

#[test]
fn a_version_marked_kept_outlives_the_thinning_that_removes_its_neighbours() {
    const TEN_MINUTES: u64 = 600;

    let (documents, bytes) = saved_series_every(30, TEN_MINUTES);
    let newest: Vec<Version> = history(&bytes).versions.into_iter().take(10).collect();

    let mut ordinary_documents = documents.clone();

    let ordinary = saved_on(&mut ordinary_documents, bytes.clone(), 30..90, TEN_MINUTES);
    let thinned_away: Vec<&Version> = newest
        .iter()
        .filter(|version| {
            history(&ordinary)
                .versions
                .iter()
                .all(|later| later.state != version.state)
        })
        .collect();
    let marked_version = thinned_away.first().unwrap();
    let marked_step: usize = marked_version
        .state
        .label
        .as_deref()
        .and_then(|label| label.strip_prefix("Step "))
        .unwrap()
        .parse()
        .unwrap();

    let marked = with_version_kept(&bytes, marked_version.index, true).unwrap();
    let mut documents = documents;

    let bytes = saved_on(&mut documents, marked.bytes, 30..90, TEN_MINUTES);

    let listed = check_listed_versions(&bytes, &documents);
    let kept: Vec<&Version> = listed
        .versions
        .iter()
        .filter(|version| version.kept)
        .collect();

    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].state, marked_version.state);
    assert!(kept[0].available);
    assert_eq!(
        load_version(&bytes, kept[0].index).unwrap().document,
        documents[marked_step]
    );
    assert_eq!(listed.versions.len(), history(&ordinary).versions.len() + 1);
    assert!(longest_delta_run(&bytes) < 8);
}

#[test]
fn only_a_listed_version_of_an_undamaged_current_file_can_be_marked() {
    let (_, bytes) = saved_series(4);
    let count = history(&bytes).versions.len();

    assert_eq!(
        with_version_kept(&bytes, count, true),
        Err(KeepError::NoSuchVersion { index: count })
    );

    let damaged = corrupt_chunk(&bytes, &MODEL_MAGIC, 1);

    assert_eq!(
        with_version_kept(&damaged, 0, true),
        Err(KeepError::FileDamaged)
    );
    assert_eq!(
        with_version_kept(b"not a model", 0, true),
        Err(KeepError::FileDamaged)
    );

    let mut newer = bytes.clone();

    newer[8..12].copy_from_slice(&(FORMAT_VERSION + 1).to_le_bytes());

    assert_eq!(
        with_version_kept(&newer, 0, true),
        Err(KeepError::FromNewerVersion)
    );

    let mut needing_more = bytes;

    push_foreign(&mut needing_more, 200, MUST_UNDERSTAND, b"future");

    assert_eq!(
        with_version_kept(&needing_more, 0, true),
        Err(KeepError::FromNewerVersion)
    );
}

#[test]
fn an_older_reader_ignores_the_kept_flag_and_still_lists_the_version() {
    #[derive(Deserialize)]
    struct OlderStateRecord {
        saved_at: u64,
        label: Option<String>,
        digest: String,
    }

    let (_, bytes) = saved_series(4);
    let marked = with_version_kept(&bytes, 1, true).unwrap();

    let older: Vec<OlderStateRecord> = info_chunks(&marked.bytes)
        .iter()
        .map(|content| from_bytes(content).unwrap())
        .collect();

    assert_eq!(older.len(), 3);
    assert_eq!(
        older[1].label,
        history(&marked.bytes).versions[1].state.label
    );
    assert_eq!(older[1].saved_at, 1_000 + SAVE_SPACING);
    assert!(!older[1].digest.is_empty());
}

#[test]
fn fields_of_a_version_record_this_version_does_not_know_survive_marking() {
    let (documents, bytes) = saved_series(4);
    let future = with_info_field(&bytes, 1, "pinned_by", serde_json::json!("future"));

    assert_eq!(history(&future), history(&bytes));

    let marked = with_version_kept(&future, 1, true).unwrap();

    let infos = info_contents(&marked.bytes);

    assert_eq!(infos[1]["pinned_by"], "future");
    assert_eq!(infos[1]["kept"], true);
    assert!(infos[0].get("pinned_by").is_none());

    check_listed_versions(&marked.bytes, &documents);
}

const FIVE_MINUTES: u64 = 300;
const SAVES_IN_A_DAY: u32 = 288;

fn a_day_of_saves(save: impl Fn(&Document, &[u8], SystemTime) -> Vec<u8>) -> (Document, Vec<u8>) {
    let mut document = with_width(10);

    let mut bytes = save_bytes(&document, None, at(1_000), None).unwrap();

    for step in 1..=SAVES_IN_A_DAY {
        document = edited(&document, 10 + step);

        let time = at(1_000 + u64::from(step) * FIVE_MINUTES);

        bytes = save(&document, &bytes, time);
    }
    (document, bytes)
}

fn versions_kept_by(retention: Retention) -> (usize, Vec<u8>) {
    let (document, bytes) = a_day_of_saves(|document, previous, time| {
        encode_keeping(
            document,
            Some(previous),
            (time, retention),
            EncodeExtras::default(),
        )
        .unwrap()
        .bytes
    });

    assert_eq!(decode(&bytes).unwrap().document, document);
    (history(&bytes).versions.len(), bytes)
}

#[test]
fn a_retention_preset_keeps_more_or_fewer_versions_and_standard_writes_what_it_always_did() {
    let (more, _) = versions_kept_by(Retention::More);
    let (standard, kept_as_standard) = versions_kept_by(Retention::Standard);
    let (fewer, _) = versions_kept_by(Retention::Fewer);

    assert!(
        more > standard && standard > fewer,
        "{more} {standard} {fewer}"
    );
    assert!(fewer >= 5, "{fewer}");

    let (_, as_before) = a_day_of_saves(|document, previous, time| {
        save_bytes(document, Some(previous), time, None).unwrap()
    });

    assert_eq!(as_before, kept_as_standard);
}

fn a_picture(fill: u8) -> Preview {
    let mut png = PNG_SIGNATURE.to_vec();

    png.extend(std::iter::repeat_n(fill, 300));
    Preview::from_png(png).unwrap()
}

fn drawn(preview: Preview) -> PreviewSlot {
    let (slot, drawing) = PreviewSlot::new();

    drawing.fill(preview);
    slot
}

fn save_with_preview(
    document: &Document,
    previous: Option<&[u8]>,
    preview: Option<&PreviewSlot>,
) -> Vec<u8> {
    encode_keeping(
        document,
        previous,
        (at(1_000), Retention::Standard),
        EncodeExtras {
            label: None,
            preview,
        },
    )
    .unwrap()
    .bytes
}

#[test]
fn a_preview_follows_the_head_and_is_read_from_the_start_of_the_file_alone() {
    let document = with_width(10);
    let picture = a_picture(7);

    let bytes = save_with_preview(&document, None, Some(&drawn(picture.clone())));

    let kinds: Vec<_> = parse(&bytes, &MODEL_MAGIC)
        .unwrap()
        .chunks()
        .filter_map(|chunk| chunk.kind)
        .take(2)
        .collect();

    assert_eq!(kinds, [ChunkKind::Head, ChunkKind::Preview]);
    assert_eq!(preview_of_prefix(&bytes), Some(picture.clone()));

    let head_and_preview = 8 + 4 + 2 * CHUNK_HEADER_LENGTH + 2 * 600;

    assert_eq!(
        preview_of_prefix(bytes.get(..head_and_preview.min(bytes.len())).unwrap()),
        Some(picture)
    );
    assert_eq!(decode(&bytes).unwrap().document, document);
    assert_eq!(decode(&bytes).unwrap().issues, Vec::<String>::new());
}

#[test]
fn a_save_without_a_picture_writes_none_and_drops_the_one_before() {
    let document = with_width(10);
    let with = save_with_preview(&document, None, Some(&drawn(a_picture(1))));

    let (declined, drawing) = PreviewSlot::new();

    drawing.decline();

    let without = save_with_preview(&edited(&document, 11), Some(&with), Some(&declined));
    let unasked = save_with_preview(&edited(&document, 12), Some(&without), None);

    assert_eq!(preview_of_prefix(&without), None);
    assert_eq!(preview_of_prefix(&unasked), None);
    assert_eq!(decode(&without).unwrap().document, edited(&document, 11));
    assert_eq!(history(&unasked).versions.len(), 2);
}

#[test]
fn a_drawing_dropped_without_a_picture_releases_the_save_at_once() {
    let (slot, drawing) = PreviewSlot::new();

    drop(drawing);

    let bytes = save_with_preview(&with_width(10), None, Some(&slot));

    assert_eq!(preview_of_prefix(&bytes), None);
}

#[test]
fn a_save_takes_the_picture_a_thread_draws_while_it_encodes() {
    let (slot, drawing) = PreviewSlot::new();
    let picture = a_picture(3);
    let sent = picture.clone();

    let drawing_thread = std::thread::spawn(move || drawing.fill(sent));

    let bytes = save_with_preview(&with_width(10), None, Some(&slot));

    drawing_thread.join().unwrap();

    assert_eq!(preview_of_prefix(&bytes), Some(picture));
}

#[test]
fn a_picture_that_never_comes_is_given_up_on_and_a_late_one_is_ignored() {
    let (slot, drawing) = PreviewSlot::new();

    assert_eq!(slot.wait_at_most(Duration::from_millis(10)), None);
    assert!(!drawing.is_wanted());

    drawing.fill(a_picture(5));

    assert_eq!(slot.wait_at_most(Duration::from_millis(10)), None);
}

#[test]
fn keeping_a_version_keeps_the_preview() {
    let first = save_with_preview(&with_width(10), None, Some(&drawn(a_picture(9))));
    let bytes = save_with_preview(
        &edited(&with_width(10), 11),
        Some(&first),
        Some(&drawn(a_picture(9))),
    );
    let index = history(&bytes).versions[0].index;

    let marked = with_version_kept(&bytes, index, true).unwrap();

    assert_eq!(preview_of_prefix(&marked.bytes), Some(a_picture(9)));
}

#[test]
fn a_preview_that_is_not_a_png_or_is_too_large_is_refused() {
    assert_eq!(
        Preview::from_png(b"GIF89a".to_vec()),
        Err(PreviewError::NotPng)
    );

    let mut huge = PNG_SIGNATURE.to_vec();

    huge.resize(MAX_PREVIEW_BYTES + 1, 0);

    assert_eq!(
        Preview::from_png(huge),
        Err(PreviewError::TooLarge {
            size: MAX_PREVIEW_BYTES + 1
        })
    );
}

#[test]
fn a_damaged_preview_is_not_read_and_the_rest_of_the_model_loads() {
    let document = with_width(10);
    let bytes = save_with_preview(&document, None, Some(&drawn(a_picture(2))));

    let damaged = corrupt_chunk(&bytes, &MODEL_MAGIC, 1);

    assert_eq!(preview_of_prefix(&damaged), None);
    assert_eq!(decode(&damaged).unwrap().document, document);
}

#[test]
fn a_chunk_after_the_head_that_is_not_a_preview_reads_as_none() {
    let bytes = save_bytes(&with_width(10), None, at(1_000), None).unwrap();

    assert_eq!(preview_of_prefix(&bytes), None);
    assert_eq!(preview_of_prefix(b""), None);
    assert_eq!(preview_of_prefix(&MODEL_MAGIC), None);
}

#[test]
fn unpacking_more_than_memory_holds_is_out_of_memory_not_an_abort() {
    const ZSTD_MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];
    const SIZE_IN_EIGHT_BYTES_IN_ONE_SEGMENT: u8 = 0b1110_0000;
    const LAST_BLOCK_OF_ONE_REPEATED_BYTE: [u8; 4] = [0b1011, 0, 0, b'a'];

    let frame = [
        ZSTD_MAGIC.as_slice(),
        &[SIZE_IN_EIGHT_BYTES_IN_ONE_SEGMENT],
        &(1_u64 << 63).to_le_bytes(),
        &LAST_BLOCK_OF_ONE_REPEATED_BYTE,
    ]
    .concat();
    let claiming = |codec, parts| Chunk {
        kind: Some(ChunkKind::Record),
        codec: Some(codec),
        flags: 0,
        tag: ChunkKind::Record as u8,
        parts,
        content_length: usize::MAX,
        payload: &frame,
        whole: &frame,
    };

    assert_eq!(
        claiming(Codec::Zstd, 1).unpack(None),
        Err(UnpackError::OutOfMemory)
    );
    assert_eq!(
        claiming(Codec::Stored, 2).unpack(None),
        Err(UnpackError::OutOfMemory)
    );
    assert_eq!(room_for(usize::MAX), Err(UnpackError::OutOfMemory));
    assert_eq!(copied(b"stored"), Ok(b"stored".to_vec()));
    assert_eq!(
        PackError::from(ZstdError::NoMemoryForOutput { needed: usize::MAX }),
        PackError::OutOfMemory
    );
    assert_eq!(
        PackError::from(ZstdError::Corrupted),
        PackError::Zstd(ZstdError::Corrupted)
    );
}

#[test]
fn growing_a_buffer_past_the_memory_available_is_refused_not_aborted() {
    let mut bytes = b"kept".to_vec();

    assert_eq!(reserve(&mut bytes, usize::MAX), Err(PackError::OutOfMemory));
    assert_eq!(append(&mut bytes, b" and more"), Ok(()));
    assert_eq!(bytes, b"kept and more");
}

#[test]
fn a_save_that_runs_out_of_memory_anywhere_in_gathering_the_model_says_so() {
    let (documents, bytes) = saved_series(4);
    let next = edited(documents.last().unwrap(), 40);
    let time = at(1_000 + 4 * SAVE_SPACING);

    let mut refusals = 0;

    for allowed in 0..10_000 {
        let saved = refusing_memory_after(allowed, || {
            encode_over(&next, Some(&bytes), time, Some("Step 4"))
        });
        match saved {
            Ok(_) => break,

            Err(error) => {
                assert_eq!(error, EncodeError::Pack(PackError::OutOfMemory));

                refusals += 1;
            }
        }
    }

    assert!(refusals > documents.len());
    assert!(refusals < 10_000);
}

#[test]
fn a_first_save_that_runs_out_of_memory_anywhere_says_so() {
    let document = with_width(10);

    let mut refusals = 0;

    for allowed in 0..10_000 {
        let saved =
            refusing_memory_after(allowed, || encode_over(&document, None, at(1_000), None));
        match saved {
            Ok(_) => break,

            Err(error) => {
                assert_eq!(error, EncodeError::Pack(PackError::OutOfMemory));

                refusals += 1;
            }
        }
    }

    assert!(refusals > 0);
    assert!(refusals < 10_000);
}
