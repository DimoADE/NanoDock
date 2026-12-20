//! Contiguous UTF-8 `StringArena`, compact `NameSpan`, and `GlobalNodeId` encoding.

/// Compact global node handle across all mounted volumes.
///
/// Layout: high 6 bits = `volume_id` (0..=63), low 26 bits = `local_id` (0..=67,108,863).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct GlobalNodeId(pub u32);

impl GlobalNodeId {
    pub const LOCAL_BITS: u32 = 26;
    pub const LOCAL_MASK: u32 = (1u32 << Self::LOCAL_BITS) - 1;
    pub const MAX_VOLUMES: u8 = 64;

    /// Packs a `(volume_id, local_id)` pair into a single 32-bit handle.
    #[inline]
    pub const fn new(volume_id: u8, local_id: u32) -> Self {
        let vol = (volume_id as u32 & 0x3F) << Self::LOCAL_BITS;
        Self(vol | (local_id & Self::LOCAL_MASK))
    }

    #[inline]
    pub const fn volume_id(self) -> u8 {
        (self.0 >> Self::LOCAL_BITS) as u8
    }

    #[inline]
    pub const fn local_id(self) -> u32 {
        self.0 & Self::LOCAL_MASK
    }

    #[inline]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// 8-byte descriptor referencing a UTF-8 slice inside a [`StringArena`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(C)]
pub struct NameSpan {
    pub offset: u32,
    pub len: u16,
    pub flags: u16,
}

impl NameSpan {
    pub const EMPTY: Self = Self {
        offset: 0,
        len: 0,
        flags: 0,
    };

    #[inline]
    pub const fn new(offset: u32, len: u16, flags: u16) -> Self {
        Self { offset, len, flags }
    }
}

/// Contiguous UTF-8 byte arena eliminating per-filename heap allocations.
#[derive(Debug, Clone, Default)]
pub struct StringArena {
    bytes: String,
}

impl StringArena {
    /// Creates an arena pre-allocated with `capacity` bytes.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            bytes: String::with_capacity(capacity),
        }
    }

    /// Reconstructs an arena directly from raw UTF-8 bytes (used by snapshot decoding).
    pub fn from_raw(bytes: Vec<u8>) -> Self {
        Self { bytes: String::from_utf8(bytes).unwrap_or_default() }
    }

    /// Appends `text` and returns its [`NameSpan`]. Safely clamps inputs exceeding `u16::MAX`
    /// on a valid UTF-8 char boundary.
    pub fn push_str(&mut self, text: &str) -> NameSpan {
        let clamped = clamp_utf8_len(text, u16::MAX as usize);
        let Ok(offset) = u32::try_from(self.bytes.len()) else {
            return NameSpan::EMPTY;
        };
        self.bytes.push_str(clamped);
        NameSpan::new(offset, clamped.len() as u16, 0)
    }

    /// Resolves a previously pushed [`NameSpan`] back into a `&str`.
    #[inline]
    pub fn slice(&self, span: NameSpan) -> &str {
        let start = span.offset as usize;
        let end = start.saturating_add(span.len as usize);
        self.bytes.get(start..end).unwrap_or_default()
    }

    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        self.bytes.as_bytes()
    }

    #[inline]
    pub fn len_bytes(&self) -> usize {
        self.bytes.len()
    }

    #[inline]
    pub fn capacity_bytes(&self) -> usize {
        self.bytes.capacity()
    }

    pub fn clear(&mut self) {
        self.bytes.clear();
    }

    pub fn shrink_to_fit(&mut self) {
        self.bytes.shrink_to_fit();
    }

    /// Reclaims excess capacity while keeping `headroom` bytes of slack to avoid immediate
    /// doubling on the next incremental insert.
    pub fn shrink_with_headroom(&mut self, headroom: usize) {
        if self.bytes.is_empty() {
            self.bytes.shrink_to_fit();
            return;
        }
        let target = self.bytes.len().saturating_add(headroom);
        if self.bytes.capacity() > target {
            self.bytes.shrink_to(target);
        } else if self.bytes.capacity() < target {
            self.bytes.reserve_exact(target - self.bytes.len());
        }
    }

    pub(crate) fn take_bytes(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.bytes).into_bytes()
    }

    pub(crate) fn restore_bytes(&mut self, bytes: Vec<u8>) {
        self.bytes = String::from_utf8(bytes).expect("compacted arena slices must stay valid UTF-8");
    }
}

fn clamp_utf8_len(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}
