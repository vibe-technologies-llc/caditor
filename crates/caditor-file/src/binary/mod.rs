mod model;
mod retention;
#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
pub(crate) mod value;

use std::borrow::Cow;

use caditor_zstd::{Level, ZstdError};
use xxhash_rust::xxh3::Xxh3;

#[cfg(test)]
pub(crate) use self::model::save_bytes;
pub(crate) use self::model::{
    Budget, EncodeError, EncodeExtras, Encoded, FreshVersion, KeepError, NotReadBack, Shared,
    decode, decode_cancellable, encode, encode_keeping, head_digest, history, load_version,
    reads_back, with_version_kept,
};
pub use self::{
    model::{FileDigest, History, MAX_DECOMPRESSED as MAX_MODEL_RECORDS, SavedState, Version},
    retention::Retention,
};
use crate::preview::{MAX_PREVIEW_BYTES, Preview};

pub(crate) type Magic = [u8; 8];

pub(crate) const MODEL_MAGIC: Magic = [0x89, b'C', b'D', b'M', b'\r', b'\n', 0x1a, b'\n'];
pub(crate) const JOURNAL_MAGIC: Magic = [0x89, b'C', b'D', b'J', b'\r', b'\n', 0x1a, b'\n'];
pub(crate) const EARLIER_BUILD_MODEL_MAGIC: Magic =
    [0x89, b'C', b'A', b'D', b'\r', b'\n', 0x1a, b'\n'];
pub(crate) const EARLIER_BUILD_JOURNAL_MAGIC: Magic =
    [0x89, b'C', b'J', b'L', b'\r', b'\n', 0x1a, b'\n'];
const SYNC: [u8; 4] = *b"CDCH";
const VERSION_LENGTH: usize = 4;
pub(crate) const CHUNK_HEADER_LENGTH: usize = 24;
const CHECKED_HEADER: std::ops::Range<usize> = 4..16;
const CHECKSUM: std::ops::Range<usize> = 16..CHUNK_HEADER_LENGTH;
const MAX_CONTENT: usize = 1 << 28;
const MAX_JOINED_CONTENT: usize = 1 << 31;
const HASHING_ALLOWANCE: usize = 4;
const SALVAGE_REACH: usize = 64;
const SAVED_LEVEL: Level = Level::BALANCED;
const RECOVERY_LEVEL: Level = Level::FAST;
pub(crate) const MUST_UNDERSTAND: u8 = 1;
const CONTINUED: u8 = 2;
const CONTINUATION: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum ChunkKind {
    Head = 1,
    Record = 2,
    VersionInfo = 3,
    VersionData = 4,
    JournalHeader = 5,
    Snapshot = 6,
    Apply = 7,
    Undo = 8,
    Redo = 9,
    Padding = 10,
    UndoLast = 11,
    RedoNext = 12,
    RebasedSnapshot = 13,
    Preview = 14,
}

impl ChunkKind {
    pub(crate) const ALL: [Self; 14] = [
        Self::Head,
        Self::Record,
        Self::VersionInfo,
        Self::VersionData,
        Self::JournalHeader,
        Self::Snapshot,
        Self::Apply,
        Self::Undo,
        Self::Redo,
        Self::Padding,
        Self::UndoLast,
        Self::RedoNext,
        Self::RebasedSnapshot,
        Self::Preview,
    ];

    fn from_byte(byte: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| *kind as u8 == byte)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Codec {
    Stored = 0,
    Zstd = 1,
    ZstdAfterNewer = 2,
}

impl Codec {
    pub(crate) const ALL: [Self; 3] = [Self::Stored, Self::Zstd, Self::ZstdAfterNewer];

    fn from_byte(byte: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|codec| *codec as u8 == byte)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Chunk<'a> {
    pub kind: Option<ChunkKind>,
    pub codec: Option<Codec>,
    pub flags: u8,
    tag: u8,
    parts: usize,
    content_length: usize,
    payload: &'a [u8],
    pub whole: &'a [u8],
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum UnpackError {
    #[error("the chunk is compressed in a way this version cannot read")]
    UnknownCodec,
    #[error("the chunk needs the newer version it was stored against")]
    MissingNewer,
    #[error("the chunk could not be decompressed: {0}")]
    Zstd(ZstdError),
    #[error("the chunk holds {actual} bytes instead of {expected}")]
    WrongLength { expected: usize, actual: usize },
    #[error("a part of the chunk could not be found again")]
    MissingPart,
    #[error("there is not enough memory to unpack the chunk")]
    OutOfMemory,
    #[error("the file holds more than this version unpacks")]
    OverBudget,
}

impl From<ZstdError> for UnpackError {
    fn from(error: ZstdError) -> Self {
        match error {
            ZstdError::OutOfMemory | ZstdError::NoMemoryForOutput { .. } => Self::OutOfMemory,
            error => Self::Zstd(error),
        }
    }
}

fn room_for(length: usize) -> Result<Vec<u8>, UnpackError> {
    let mut content = Vec::new();

    content
        .try_reserve_exact(length)
        .map_err(|_| UnpackError::OutOfMemory)?;
    Ok(content)
}

fn copied(bytes: &[u8]) -> Result<Vec<u8>, UnpackError> {
    let mut copy = room_for(bytes.len())?;

    copy.extend_from_slice(bytes);
    Ok(copy)
}

impl<'a> Chunk<'a> {
    pub fn content_length(&self) -> usize {
        self.content_length
    }

    pub fn must_understand(&self) -> bool {
        self.flags & MUST_UNDERSTAND != 0
    }

    fn continues(&self) -> bool {
        self.flags & CONTINUED != 0
    }

    fn is_continuation(&self) -> bool {
        self.flags & CONTINUATION != 0
    }

    fn followed_by(&self, next: &Self, whole: Option<&'a [u8]>) -> Option<Self> {
        let content_length = self
            .content_length
            .checked_add(next.content_length)
            .filter(|length| *length <= MAX_JOINED_CONTENT)?;
        (next.tag == self.tag && next.is_continuation()).then_some(Self {
            flags: (self.flags & !CONTINUED) | (next.flags & CONTINUED),
            parts: self.parts.checked_add(1)?,
            content_length,
            whole: whole?,
            ..*self
        })
    }

    #[cfg(test)]
    pub(crate) fn parts(&self) -> usize {
        self.parts
    }

    pub fn unpack(&self, newer: Option<&[u8]>) -> Result<Vec<u8>, UnpackError> {
        if self.parts == 1 {
            return self.unpack_part(newer);
        }

        let mut content = room_for(self.content_length)?;
        let mut position = 0;

        while position < self.whole.len() {
            let (part, end, _, _) =
                chunk_at(self.whole, position).ok_or(UnpackError::MissingPart)?;

            content.extend_from_slice(&part.unpack_part(newer)?);
            position = end;
        }

        if content.len() != self.content_length {
            return Err(UnpackError::WrongLength {
                expected: self.content_length,
                actual: content.len(),
            });
        }
        Ok(content)
    }

    fn unpack_part(&self, newer: Option<&[u8]>) -> Result<Vec<u8>, UnpackError> {
        let content = match self.codec {
            Some(Codec::Stored) => copied(self.payload)?,
            Some(Codec::Zstd) => caditor_zstd::decompress(self.payload, self.content_length)?,
            Some(Codec::ZstdAfterNewer) => caditor_zstd::decompress_after(
                self.payload,
                newer.ok_or(UnpackError::MissingNewer)?,
                self.content_length,
            )?,
            None => return Err(UnpackError::UnknownCodec),
        };

        if content.len() != self.content_length {
            return Err(UnpackError::WrongLength {
                expected: self.content_length,
                actual: content.len(),
            });
        }
        Ok(content)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Piece<'a> {
    Chunk(Chunk<'a>),
    Damaged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Container<'a> {
    pub version: u32,
    pub pieces: Vec<Piece<'a>>,
}

impl<'a> Container<'a> {
    #[cfg(test)]
    pub fn chunks(&self) -> impl Iterator<Item = Chunk<'a>> + '_ {
        self.pieces.iter().filter_map(|piece| match piece {
            Piece::Chunk(chunk) => Some(*chunk),
            Piece::Damaged => None,
        })
    }
}

pub(crate) fn damaged(pieces: &[Piece<'_>]) -> usize {
    pieces
        .iter()
        .filter(|piece| **piece == Piece::Damaged)
        .count()
}

pub(crate) fn parse<'a>(bytes: &'a [u8], magic: &Magic) -> Option<Container<'a>> {
    parse_scanned(bytes, magic).map(|(container, _)| container)
}

fn parse_scanned<'a>(bytes: &'a [u8], magic: &Magic) -> Option<(Container<'a>, usize)> {
    let rest = bytes.strip_prefix(magic)?;
    let version = u32::from_le_bytes(rest.get(..VERSION_LENGTH)?.try_into().ok()?);
    let body = rest.get(VERSION_LENGTH..)?;
    let (pieces, scanned) = scan_body(body);
    Some((Container { version, pieces }, scanned))
}

pub(crate) fn preview_of_prefix(prefix: &[u8]) -> Option<Preview> {
    let rest = prefix.strip_prefix(&MODEL_MAGIC)?;
    let body = rest.get(VERSION_LENGTH..)?;
    let mut hashing_budget = body.len().saturating_mul(HASHING_ALLOWANCE);

    let (head, after_head) = read_chunk(body, 0, &mut hashing_budget).ok()?;

    if head.kind != Some(ChunkKind::Head) || head.continues() {
        return None;
    }

    let (chunk, _) = read_chunk(body, after_head, &mut hashing_budget).ok()?;

    if chunk.kind != Some(ChunkKind::Preview) || chunk.continues() || chunk.is_continuation() {
        return None;
    }

    if chunk.content_length() > MAX_PREVIEW_BYTES {
        return None;
    }
    Preview::from_png(chunk.unpack(None).ok()?).ok()
}

pub(crate) fn first_chunk_of_prefix<'a>(prefix: &'a [u8], magic: &Magic) -> Option<Chunk<'a>> {
    let rest = prefix.strip_prefix(magic)?;
    let body = rest.get(VERSION_LENGTH..)?;
    let mut hashing_budget = body.len().saturating_mul(HASHING_ALLOWANCE);

    let (chunk, _) = read_chunk(body, 0, &mut hashing_budget).ok()?;

    (!chunk.continues() && !chunk.is_continuation()).then_some(chunk)
}

pub(crate) fn salvage(bytes: &[u8], leading: ChunkKind) -> Option<Vec<Piece<'_>>> {
    let reach = bytes.len().min(SALVAGE_REACH);
    let start = next_sync(bytes.get(..reach)?, 0);
    let body = bytes.get(start..)?;
    let mut hashing_budget = body.len().saturating_mul(HASHING_ALLOWANCE);

    let (first, _) = read_chunk(body, 0, &mut hashing_budget).ok()?;
    (first.kind == Some(leading)).then(|| parse_body(body))
}

fn parse_body(body: &[u8]) -> Vec<Piece<'_>> {
    scan_body(body).0
}

fn scan_body(body: &[u8]) -> (Vec<Piece<'_>>, usize) {
    let mut pieces = Pieces::default();
    let mut position = 0;
    let allowance = body.len().saturating_mul(HASHING_ALLOWANCE);
    let mut hashing_budget = allowance;
    let mut skipped = 0;

    while position < body.len() {
        match read_chunk(body, position, &mut hashing_budget) {
            Ok((chunk, next)) => {
                pieces.add(body, position, chunk, next);
                position = next;
            }

            Err(Rejected::Chunk) => {
                pieces.damaged();

                let next = next_sync(body, position + 1);

                skipped += next - position;
                position = next;
            }

            Err(Rejected::OverBudget) => {
                pieces.damaged();
                break;
            }
        }
    }
    (pieces.finish(), allowance - hashing_budget + skipped)
}

#[derive(Default)]
struct Pieces<'a> {
    done: Vec<Piece<'a>>,
    open: Option<(usize, Chunk<'a>)>,
}

impl<'a> Pieces<'a> {
    fn add(&mut self, body: &'a [u8], start: usize, chunk: Chunk<'a>, end: usize) {
        let (start, chunk) = match self.open.take() {
            Some((open_start, open)) => match open.followed_by(&chunk, body.get(open_start..end)) {
                Some(joined) => (open_start, joined),

                None => {
                    self.damaged();
                    (start, chunk)
                }
            },
            None => (start, chunk),
        };
        if chunk.parts == 1 && chunk.is_continuation() {
            self.damaged();
        } else if chunk.continues() {
            self.open = Some((start, chunk));
        } else {
            self.done.push(Piece::Chunk(chunk));
        }
    }

    fn damaged(&mut self) {
        self.open = None;

        if self.done.last() != Some(&Piece::Damaged) {
            self.done.push(Piece::Damaged);
        }
    }

    fn finish(mut self) -> Vec<Piece<'a>> {
        if self.open.is_some() {
            self.damaged();
        }
        self.done
    }
}

fn next_sync(body: &[u8], from: usize) -> usize {
    body.get(from..)
        .and_then(|rest| rest.windows(SYNC.len()).position(|window| window == SYNC))
        .map_or(body.len(), |offset| from + offset)
}

enum Rejected {
    Chunk,
    OverBudget,
}

fn read_chunk<'a>(
    body: &'a [u8],
    position: usize,
    hashing_budget: &mut usize,
) -> Result<(Chunk<'a>, usize), Rejected> {
    let (chunk, end, header, checksum) = chunk_at(body, position).ok_or(Rejected::Chunk)?;

    *hashing_budget = hashing_budget
        .checked_sub(chunk.payload.len())
        .ok_or(Rejected::OverBudget)?;

    if checksum_of(header, chunk.payload) != checksum {
        return Err(Rejected::Chunk);
    }
    Ok((chunk, end))
}

fn chunk_at(body: &[u8], position: usize) -> Option<(Chunk<'_>, usize, &[u8], u64)> {
    let header = body.get(position..position.checked_add(CHUNK_HEADER_LENGTH)?)?;

    if header.get(..SYNC.len())? != SYNC {
        return None;
    }

    let kind = *header.get(4)?;
    let codec = *header.get(5)?;
    let flags = *header.get(6)?;
    let stored_length = u32::from_le_bytes(header.get(8..12)?.try_into().ok()?) as usize;
    let content_length = u32::from_le_bytes(header.get(12..16)?.try_into().ok()?) as usize;
    let checksum = u64::from_le_bytes(header.get(CHECKSUM)?.try_into().ok()?);

    if content_length > MAX_CONTENT {
        return None;
    }

    let payload_start = position + CHUNK_HEADER_LENGTH;
    let end = payload_start.checked_add(stored_length)?;

    let payload = body.get(payload_start..end)?;
    Some((
        Chunk {
            kind: ChunkKind::from_byte(kind),
            codec: Codec::from_byte(codec),
            flags,
            tag: kind,
            parts: 1,
            content_length,
            payload,
            whole: body.get(position..end)?,
        },
        end,
        header.get(CHECKED_HEADER)?,
        checksum,
    ))
}

fn checksum_of(header: &[u8], payload: &[u8]) -> u64 {
    let mut hasher = Xxh3::new();

    hasher.update(header);
    hasher.update(payload);
    hasher.digest()
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum PackError {
    #[error("a part of the model is too large to store")]
    TooLarge,
    #[error("there is not enough memory to store the model")]
    OutOfMemory,
    #[error("a part of the model could not be compressed: {0}")]
    Zstd(ZstdError),
}

impl From<ZstdError> for PackError {
    fn from(error: ZstdError) -> Self {
        match error {
            ZstdError::OutOfMemory | ZstdError::NoMemoryForOutput { .. } => Self::OutOfMemory,
            error => Self::Zstd(error),
        }
    }
}

pub(crate) fn start_file(magic: &Magic, version: u32) -> Vec<u8> {
    let mut bytes = magic.to_vec();

    bytes.extend_from_slice(&version.to_le_bytes());
    bytes
}

pub(crate) fn push_packed(
    bytes: &mut Vec<u8>,
    kind: ChunkKind,
    content: &[u8],
) -> Result<(), PackError> {
    push_packed_at(bytes, kind, content, SAVED_LEVEL)
}

pub(crate) fn push_packed_for_recovery(
    bytes: &mut Vec<u8>,
    kind: ChunkKind,
    content: &[u8],
) -> Result<(), PackError> {
    push_packed_at(bytes, kind, content, RECOVERY_LEVEL)
}

fn push_packed_at(
    bytes: &mut Vec<u8>,
    kind: ChunkKind,
    content: &[u8],
    level: Level,
) -> Result<(), PackError> {
    push_slices(bytes, content, |slice, flags, bytes| {
        let compressed = caditor_zstd::compress(slice, level)?;
        if compressed.len() < slice.len() {
            push_chunk(bytes, kind, Codec::Zstd, flags, slice.len(), &compressed)
        } else {
            push_chunk(bytes, kind, Codec::Stored, flags, slice.len(), slice)
        }
    })
}

pub(crate) fn push_packed_after(
    bytes: &mut Vec<u8>,
    kind: ChunkKind,
    content: &[u8],
    newer: &[u8],
) -> Result<(), PackError> {
    let content = delta_content(content);
    push_slices(bytes, &content, |slice, flags, bytes| {
        let compressed = caditor_zstd::compress_after(slice, newer, SAVED_LEVEL)?;
        push_chunk(
            bytes,
            kind,
            Codec::ZstdAfterNewer,
            flags,
            slice.len(),
            &compressed,
        )
    })
}

pub(crate) fn push_padding(bytes: &mut Vec<u8>, length: usize) -> Result<(), PackError> {
    let zeros = vec![0; length.saturating_sub(CHUNK_HEADER_LENGTH)];
    push_chunk(
        bytes,
        ChunkKind::Padding,
        Codec::Stored,
        0,
        zeros.len(),
        &zeros,
    )
}

fn push_slices(
    bytes: &mut Vec<u8>,
    content: &[u8],
    mut push: impl FnMut(&[u8], u8, &mut Vec<u8>) -> Result<(), PackError>,
) -> Result<(), PackError> {
    if content.len() > MAX_JOINED_CONTENT {
        return Err(PackError::TooLarge);
    }

    let mut slices = content.chunks(slice_length()).peekable();

    if slices.peek().is_none() {
        return push(content, 0, bytes);
    }

    let mut follows = 0;

    while let Some(slice) = slices.next() {
        let continued = if slices.peek().is_some() {
            CONTINUED
        } else {
            0
        };

        push(slice, follows | continued, bytes)?;
        follows = CONTINUATION;
    }
    Ok(())
}

fn delta_content(content: &[u8]) -> Cow<'_, [u8]> {
    #[cfg(test)]
    if testing::deltas_damaged() {
        let mut damaged = content.to_vec();

        if let Some(last) = damaged.last_mut() {
            *last ^= 0x55;
        }

        return Cow::Owned(damaged);
    }
    Cow::Borrowed(content)
}

fn slice_length() -> usize {
    #[cfg(test)]
    if let Some(length) = testing::slice_length() {
        return length;
    }
    MAX_CONTENT
}

fn push_chunk(
    bytes: &mut Vec<u8>,
    kind: ChunkKind,
    codec: Codec,
    flags: u8,
    content_length: usize,
    payload: &[u8],
) -> Result<(), PackError> {
    push_raw(
        bytes,
        [kind as u8, codec as u8, flags],
        content_length,
        payload,
    )
}

fn push_raw(
    bytes: &mut Vec<u8>,
    [kind, codec, flags]: [u8; 3],
    content_length: usize,
    payload: &[u8],
) -> Result<(), PackError> {
    if content_length > MAX_CONTENT {
        return Err(PackError::TooLarge);
    }

    let stored = u32::try_from(payload.len()).map_err(|_| PackError::TooLarge)?;
    let content = u32::try_from(content_length).map_err(|_| PackError::TooLarge)?;
    let mut header = [0_u8; CHUNK_HEADER_LENGTH];

    let fields = [
        SYNC.as_slice(),
        &[kind, codec, flags, 0],
        &stored.to_le_bytes(),
        &content.to_le_bytes(),
    ]
    .concat();

    for (slot, byte) in header.iter_mut().zip(fields) {
        *slot = byte;
    }

    let checksum = checksum_of(header.get(CHECKED_HEADER).unwrap_or_default(), payload);

    write_checksum(&mut header, checksum);
    reserve(bytes, CHUNK_HEADER_LENGTH.saturating_add(payload.len()))?;
    bytes.extend_from_slice(&header);
    bytes.extend_from_slice(payload);
    Ok(())
}

pub(crate) fn reserve(bytes: &mut Vec<u8>, additional: usize) -> Result<(), PackError> {
    #[cfg(test)]
    if testing::refuses_reservation() {
        return Err(PackError::OutOfMemory);
    }
    bytes
        .try_reserve(additional)
        .map_err(|_| PackError::OutOfMemory)
}

pub(crate) fn append(bytes: &mut Vec<u8>, extra: &[u8]) -> Result<(), PackError> {
    reserve(bytes, extra.len())?;
    bytes.extend_from_slice(extra);
    Ok(())
}

fn write_checksum(header: &mut [u8], checksum: u64) {
    let slots = header.get_mut(CHECKSUM).unwrap_or_default();

    for (slot, byte) in slots.iter_mut().zip(checksum.to_le_bytes()) {
        *slot = byte;
    }
}

#[cfg(any(test, feature = "fuzzing"))]
pub(crate) fn reseal(bytes: &[u8]) -> Vec<u8> {
    let mut sealed = bytes.to_vec();
    let start = size_of::<Magic>() + VERSION_LENGTH;

    let Some(body) = sealed.get_mut(start..) else {
        return sealed;
    };
    let mut position = 0;

    while position < body.len() {
        let Some((end, checksum)) = chunk_at(body, position)
            .map(|(chunk, end, header, _)| (end, checksum_of(header, chunk.payload)))
        else {
            position += 1;
            continue;
        };

        if let Some(header) = body.get_mut(position..position + CHUNK_HEADER_LENGTH) {
            write_checksum(header, checksum);
        }

        position = end;
    }
    sealed
}
