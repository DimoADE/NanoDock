//! Pure-Rust IEEE 802.3 CRC32 checksum implementation for `NSIDX01` snapshot integrity.

const CRC32_POLY: u32 = 0xEDB8_8320;

const fn build_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut c = i as u32;
        let mut j = 0;
        while j < 8 {
            if (c & 1) != 0 {
                c = CRC32_POLY ^ (c >> 1);
            } else {
                c >>= 1;
            }
            j += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

static CRC32_TABLE: [u32; 256] = build_table();

/// Streaming IEEE 802.3 CRC32 hasher for chunked snapshot I/O without full-file buffering.
#[derive(Debug, Clone)]
pub struct Crc32Hasher {
    crc: u32,
}

impl Default for Crc32Hasher {
    fn default() -> Self {
        Self::new()
    }
}

impl Crc32Hasher {
    #[inline]
    pub const fn new() -> Self {
        Self { crc: 0xFFFF_FFFF }
    }

    #[inline]
    pub fn update(&mut self, bytes: &[u8]) {
        let mut crc = self.crc;
        for &b in bytes {
            let idx = ((crc ^ u32::from(b)) & 0xFF) as usize;
            crc = CRC32_TABLE[idx] ^ (crc >> 8);
        }
        self.crc = crc;
    }

    #[inline]
    pub const fn finalize(self) -> u32 {
        !self.crc
    }
}

/// Computes the standard IEEE 802.3 CRC32 checksum over `bytes`.
pub fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut hasher = Crc32Hasher::new();
    hasher.update(bytes);
    hasher.finalize()
}
