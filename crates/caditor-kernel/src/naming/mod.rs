use std::cmp::Ordering;

mod digest;
mod rank;
#[cfg(test)]
mod rank_tests;
mod reference;
#[cfg(test)]
mod reference_tests;
#[cfg(test)]
mod tests;

pub(crate) use self::digest::Digest;
pub use self::reference::{
    EdgeNaming, EdgeReference, FaceReference, ReferenceError, faces_around_vertices, vertex_names,
};
use crate::profile::{PieceId, RegionKey};

const SIDE_FACE: u8 = 0x01;
const START_CAP: u8 = 0x02;
const END_CAP: u8 = 0x03;
const BLEND_FACE: u8 = 0x04;
const CORNER_FACE: u8 = 0x05;
const SHELL_FACE: u8 = 0x06;
const IMPORTED_FACE: u8 = 0x07;
const PATTERN_FACE: u8 = 0x08;
const SIDE_BEHIND_FACE: u8 = 0x09;
const SPLIT_FACE: u8 = 0x0a;
const CLOSURE_FACE: u8 = 0x0b;
const THREAD_FACE: u8 = 0x0c;
const SWEPT_FACE: u8 = 0x0d;
const PATH_BEND: u8 = 0x0e;
const COIL_FACE: u8 = 0x0f;
const EDGE_BETWEEN: u8 = 0x10;
const EDGE_BETWEEN_AT: u8 = 0x11;
const SEAM_EDGE: u8 = 0x12;
const EDGE_OCCURRENCE: u8 = 0x13;
const LOFTED_FACE: u8 = 0x14;
const VERTEX_OF_FACES: u8 = 0x20;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum SplitPiece {
    Inside,
    Outside,
}

impl SplitPiece {
    fn tag(self) -> u8 {
        match self {
            Self::Inside => 1,
            Self::Outside => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct FaceName(u128);

impl FaceName {
    pub const NONE: Self = Self(0);

    pub fn is_none(self) -> bool {
        self == Self::NONE
    }

    pub fn from_digest(digest: u128) -> Self {
        Self(digest)
    }

    pub fn digest(self) -> u128 {
        self.0
    }

    pub fn side(feature: u64, piece: &PieceId) -> Self {
        let mut digest = Digest::new(SIDE_FACE);

        digest.u64(feature);
        piece.write(&mut digest);
        Self(digest.finish())
    }

    pub fn side_behind(feature: u64, piece: &PieceId) -> Self {
        let mut digest = Digest::new(SIDE_BEHIND_FACE);

        digest.u64(feature);
        piece.write(&mut digest);
        Self(digest.finish())
    }

    pub fn start_cap(feature: u64, region: RegionKey) -> Self {
        Self::cap(START_CAP, feature, region)
    }

    pub fn end_cap(feature: u64, region: RegionKey) -> Self {
        Self::cap(END_CAP, feature, region)
    }

    pub fn blend(feature: u64, edge: EdgeName) -> Self {
        let mut digest = Digest::new(BLEND_FACE);

        digest.u64(feature);
        digest.u128(edge.0);
        Self(digest.finish())
    }

    pub fn corner(feature: u64, vertex: VertexName) -> Self {
        let mut digest = Digest::new(CORNER_FACE);

        digest.u64(feature);
        digest.u128(vertex.0);
        Self(digest.finish())
    }

    pub fn shell(feature: u64, original: FaceName) -> Self {
        let mut digest = Digest::new(SHELL_FACE);

        digest.u64(feature);
        digest.u128(original.0);
        Self(digest.finish())
    }

    pub fn imported(feature: u64, index: u32) -> Self {
        let mut digest = Digest::new(IMPORTED_FACE);

        digest.u64(feature);
        digest.u32(index);
        Self(digest.finish())
    }

    pub fn pattern(feature: u64, copy: [u32; 2], original: FaceName) -> Self {
        let mut digest = Digest::new(PATTERN_FACE);

        digest.u64(feature);

        for step in copy {
            digest.u32(step);
        }

        digest.u128(original.0);
        Self(digest.finish())
    }

    pub fn split(feature: u64, original: FaceName, piece: SplitPiece) -> Self {
        let mut digest = Digest::new(SPLIT_FACE);

        digest.u64(feature);
        digest.u128(original.0);
        digest.byte(piece.tag());
        Self(digest.finish())
    }

    pub fn closure(feature: u64, edges: impl IntoIterator<Item = EdgeName>) -> Self {
        let mut edges: Vec<EdgeName> = edges.into_iter().collect();

        edges.sort_unstable();
        edges.dedup();

        let mut digest = Digest::new(CLOSURE_FACE);

        digest.u64(feature);
        digest.count(edges.len());

        for edge in edges {
            digest.u128(edge.0);
        }
        Self(digest.finish())
    }

    pub fn thread(feature: u64, part: u64) -> Self {
        let mut digest = Digest::new(THREAD_FACE);

        digest.u64(feature);
        digest.u64(part);
        Self(digest.finish())
    }

    pub fn coil(feature: u64, part: u64) -> Self {
        let mut digest = Digest::new(COIL_FACE);

        digest.u64(feature);
        digest.u64(part);
        Self(digest.finish())
    }

    pub fn swept(feature: u64, piece: &PieceId, path: u128, part: u8) -> Self {
        let mut digest = Digest::new(SWEPT_FACE);

        digest.u64(feature);
        piece.write(&mut digest);
        digest.u128(path);
        digest.byte(part);
        Self(digest.finish())
    }

    pub fn lofted(feature: u64, piece: &PieceId, part: u32, leg: u32) -> Self {
        let mut digest = Digest::new(LOFTED_FACE);

        digest.u64(feature);
        piece.write(&mut digest);
        digest.u32(part);
        digest.u32(leg);
        Self(digest.finish())
    }

    fn cap(tag: u8, feature: u64, region: RegionKey) -> Self {
        let mut digest = Digest::new(tag);

        digest.u64(feature);
        digest.u128(region.digest());
        Self(digest.finish())
    }
}

pub(crate) fn path_bend(before: u128, after: u128) -> u128 {
    let mut digest = Digest::new(PATH_BEND);

    digest.u128(before);
    digest.u128(after);
    digest.finish()
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct VertexName(u128);

impl VertexName {
    pub fn from_digest(digest: u128) -> Self {
        Self(digest)
    }

    pub fn digest(self) -> u128 {
        self.0
    }

    pub fn of_faces(faces: impl IntoIterator<Item = FaceName>) -> Self {
        let mut faces: Vec<FaceName> = faces.into_iter().collect();

        faces.sort_unstable();
        faces.dedup();

        let mut digest = Digest::new(VERTEX_OF_FACES);

        digest.count(faces.len());

        for face in faces {
            digest.u128(face.0);
        }
        Self(digest.finish())
    }
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct EdgeName(u128);

impl EdgeName {
    pub const NONE: Self = Self(0);

    pub fn is_none(self) -> bool {
        self == Self::NONE
    }

    pub fn from_digest(digest: u128) -> Self {
        Self(digest)
    }

    pub fn digest(self) -> u128 {
        self.0
    }

    pub fn between(first: FaceName, second: FaceName) -> Self {
        let (low, high) = if first <= second {
            (first, second)
        } else {
            (second, first)
        };
        let mut digest = Digest::new(EDGE_BETWEEN);

        digest.u128(low.0);
        digest.u128(high.0);
        Self(digest.finish())
    }

    pub fn between_at(left: FaceName, right: FaceName, from: VertexName, to: VertexName) -> Self {
        let (left, right, from, to) = match from.cmp(&to) {
            Ordering::Less => (left, right, from, to),
            Ordering::Greater => (right, left, to, from),
            Ordering::Equal => (left.min(right), left.max(right), from, to),
        };
        let mut digest = Digest::new(EDGE_BETWEEN_AT);

        digest.u128(left.0);
        digest.u128(right.0);
        digest.u128(from.0);
        digest.u128(to.0);
        Self(digest.finish())
    }

    pub fn seam(face: FaceName) -> Self {
        let mut digest = Digest::new(SEAM_EDGE);

        digest.u128(face.0);
        Self(digest.finish())
    }

    pub fn occurrence(base: Self, index: u32) -> Self {
        let mut digest = Digest::new(EDGE_OCCURRENCE);

        digest.u128(base.0);
        digest.u32(index);
        Self(digest.finish())
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum FaceOrigin {
    Side {
        feature: u64,
        entity: u64,
    },
    StartCap {
        feature: u64,
    },
    EndCap {
        feature: u64,
    },
    Fillet {
        feature: u64,
    },
    Chamfer {
        feature: u64,
    },
    Shell {
        feature: u64,
    },
    Imported {
        feature: u64,
        face: u32,
    },
    Copy {
        copy: FaceCopy,
        feature: u64,
        made: Made,
    },
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct FaceCopy {
    pub pattern: u64,
    pub index: [u32; 2],
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum Made {
    Side { entity: u64 },
    StartCap,
    EndCap,
    Fillet,
    Chamfer,
    Shell,
    Imported { face: u32 },
}

impl FaceOrigin {
    pub fn feature(&self) -> u64 {
        match self {
            Self::Side { feature, .. }
            | Self::StartCap { feature }
            | Self::EndCap { feature }
            | Self::Fillet { feature }
            | Self::Chamfer { feature }
            | Self::Shell { feature }
            | Self::Imported { feature, .. }
            | Self::Copy { feature, .. } => *feature,
        }
    }

    pub fn features(&self) -> Vec<u64> {
        match self {
            Self::Copy { copy, feature, .. } => vec![*feature, copy.pattern],
            _ => vec![self.feature()],
        }
    }

    pub fn entity(&self) -> Option<u64> {
        match self.original() {
            Self::Side { entity, .. } => Some(entity),
            _ => None,
        }
    }

    pub fn copy(&self) -> Option<FaceCopy> {
        match self {
            Self::Copy { copy, .. } => Some(*copy),
            _ => None,
        }
    }

    pub fn original(self) -> Self {
        let Self::Copy { feature, made, .. } = self else {
            return self;
        };
        match made {
            Made::Side { entity } => Self::Side { feature, entity },
            Made::StartCap => Self::StartCap { feature },
            Made::EndCap => Self::EndCap { feature },
            Made::Fillet => Self::Fillet { feature },
            Made::Chamfer => Self::Chamfer { feature },
            Made::Shell => Self::Shell { feature },
            Made::Imported { face } => Self::Imported { feature, face },
        }
    }

    #[must_use]
    pub fn copied(self, copy: FaceCopy) -> Self {
        let original = self.original();
        let made = match original {
            Self::Side { entity, .. } => Made::Side { entity },
            Self::StartCap { .. } => Made::StartCap,
            Self::EndCap { .. } => Made::EndCap,
            Self::Fillet { .. } => Made::Fillet,
            Self::Chamfer { .. } => Made::Chamfer,
            Self::Shell { .. } => Made::Shell,
            Self::Imported { face, .. } => Made::Imported { face },
            Self::Copy { made, .. } => made,
        };
        Self::Copy {
            copy,
            feature: original.feature(),
            made,
        }
    }

    #[must_use]
    pub fn with_features(self, rename: &dyn Fn(u64) -> u64) -> Self {
        match self {
            Self::Side { feature, entity } => Self::Side {
                feature: rename(feature),
                entity,
            },
            Self::StartCap { feature } => Self::StartCap {
                feature: rename(feature),
            },
            Self::EndCap { feature } => Self::EndCap {
                feature: rename(feature),
            },
            Self::Fillet { feature } => Self::Fillet {
                feature: rename(feature),
            },
            Self::Chamfer { feature } => Self::Chamfer {
                feature: rename(feature),
            },
            Self::Shell { feature } => Self::Shell {
                feature: rename(feature),
            },
            Self::Imported { feature, face } => Self::Imported {
                feature: rename(feature),
                face,
            },
            Self::Copy {
                copy,
                feature,
                made,
            } => Self::Copy {
                copy: FaceCopy {
                    pattern: rename(copy.pattern),
                    index: copy.index,
                },
                feature: rename(feature),
                made,
            },
        }
    }

    pub fn with_copy(self, copy: Option<FaceCopy>) -> Self {
        match copy {
            Some(copy) => self.copied(copy),
            None => self.original(),
        }
    }
}

const OCCURRENCE_GRID: f64 = 100.0 * crate::tolerance::LINEAR_RESOLUTION;

pub(crate) fn occurrence_order(point: caditor_geometry::Point3) -> [i64; 3] {
    let cell = |coordinate: f64| {
        let scaled = (coordinate / OCCURRENCE_GRID).round();
        if scaled.is_finite() { scaled as i64 } else { 0 }
    };
    [cell(point.x), cell(point.y), cell(point.z)]
}
