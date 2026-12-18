//! Core NTFS/ReFS MFT & USN types adapted from `wangfu91/usn-journal-rs` (MIT).
//!
//! Pure data definitions with zero OS handle ownership so both `shell-search` and
//! `nanosearch-svc` share identical wire & index representations.

/// File Identifier supporting both 64-bit NTFS (`USN_RECORD_V2`) and 128-bit ReFS (`USN_RECORD_V3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Fid(pub u128);

impl Fid {
    /// Creates a `Fid` from a 64-bit NTFS file reference number.
    #[inline]
    pub const fn from_ntfs(raw: u64) -> Self {
        Self(raw as u128)
    }

    /// Creates a `Fid` from a 128-bit ReFS `FILE_ID_128` little-endian byte array.
    #[inline]
    pub const fn from_refs_bytes(bytes: [u8; 16]) -> Self {
        Self(u128::from_le_bytes(bytes))
    }

    /// Returns the raw 128-bit representation.
    #[inline]
    pub const fn raw(self) -> u128 {
        self.0
    }
}

/// Update Sequence Number (`i64` in Win32 `USN`).
pub type Usn = i64;

/// Underlying filesystem indexing capability of a volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VolumeFsKind {
    Ntfs,
    Refs,
    FallbackWalk,
}

impl VolumeFsKind {
    #[inline]
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Ntfs => 1,
            Self::Refs => 2,
            Self::FallbackWalk => 3,
        }
    }

    #[inline]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            1 => Some(Self::Ntfs),
            2 => Some(Self::Refs),
            3 => Some(Self::FallbackWalk),
            _ => None,
        }
    }
}

/// Metadata describing a local mounted volume eligible for indexing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeDescriptor {
    pub mount_point: String,
    pub volume_guid: String,
    pub label: String,
    pub fs_kind: VolumeFsKind,
    pub is_removable: bool,
}

/// Snapshot of `FSCTL_QUERY_USN_JOURNAL` (`USN_JOURNAL_DATA_V2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UsnJournalInfo {
    pub usn_journal_id: u64,
    pub first_usn: Usn,
    pub next_usn: Usn,
    pub lowest_valid_usn: Usn,
    pub max_usn: Usn,
    pub min_supported_major_version: u16,
    pub max_supported_major_version: u16,
}

/// Zero-allocation borrowed view into a parsed `USN_RECORD_V2` or `USN_RECORD_V3` kernel entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawUsnRecordRef<'a> {
    pub fid: Fid,
    pub parent_fid: Fid,
    pub usn: Usn,
    pub timestamp_100ns: i64,
    pub reason: u32,
    pub file_attributes: u32,
    pub name_utf16: &'a [u16],
}

/// Standard Win32 USN reason bitmask constants (`winioctl.h`).
pub mod reason {
    pub const DATA_OVERWRITE: u32 = 0x0000_0001;
    pub const DATA_EXTEND: u32 = 0x0000_0002;
    pub const DATA_TRUNCATION: u32 = 0x0000_0004;
    pub const FILE_CREATE: u32 = 0x0000_0100;
    pub const FILE_DELETE: u32 = 0x0000_0200;
    pub const BASIC_INFO_CHANGE: u32 = 0x0000_8000;
    pub const HARD_LINK_CHANGE: u32 = 0x0001_0000;
    pub const RENAME_OLD_NAME: u32 = 0x0000_1000;
    pub const RENAME_NEW_NAME: u32 = 0x0000_2000;
    pub const CLOSE: u32 = 0x8000_0000;

    /// Combined mask watched for live incremental index updates.
    pub const WATCH_MASK: u32 = DATA_OVERWRITE
        | DATA_EXTEND
        | DATA_TRUNCATION
        | FILE_CREATE
        | FILE_DELETE
        | BASIC_INFO_CHANGE
        | HARD_LINK_CHANGE
        | RENAME_OLD_NAME
        | RENAME_NEW_NAME
        | CLOSE;
}

/// Standard Win32 file attribute flags relevant to indexing.
pub mod file_attr {
    pub const HIDDEN: u32 = 0x0000_0002;
    pub const SYSTEM: u32 = 0x0000_0004;
    pub const DIRECTORY: u32 = 0x0000_0010;
    pub const REPARSE_POINT: u32 = 0x0000_0400;
}
