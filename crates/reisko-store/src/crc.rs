//! The CRC-32 checksum of the pack format.

/// The reflected form of the polynomial of CRC-32.
const POLYNOMIAL: u32 = 0xEDB8_8320;

/// The checksum contribution of every byte value.
const TABLE: [u32; 256] = table();

const fn table() -> [u32; 256] {
    let mut table = [0; 256];
    let mut index = 0;
    let mut byte: u32 = 0;
    while index < 256 {
        let mut value = byte;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 1 == 1 {
                (value >> 1) ^ POLYNOMIAL
            } else {
                value >> 1
            };
            bit += 1;
        }
        table[index] = value;
        index += 1;
        byte += 1;
    }
    table
}

/// Returns the CRC-32 checksum of some bytes.
///
/// This is the checksum of ISO 3309 and ITU-T V.42, as used by Ethernet,
/// gzip and PNG: the polynomial 0x04C11DB7 in reflected form, with an
/// initial value and a final inversion of all bits.
///
/// The pack format uses it to notice damaged bytes when a pack is read. It
/// does not protect against deliberate changes. The content hashes in the
/// manifest of a pack do that.
///
/// # Examples
///
/// ```
/// use reisko_store::crc32;
///
/// // The check value of the standard.
/// assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
/// assert_eq!(crc32(b""), 0);
/// ```
#[must_use]
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut running = Running::new();
    running.add(bytes);
    running.finish()
}

/// A CRC-32 checksum of bytes that arrive in parts.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Running(u32);

impl Running {
    /// Starts a checksum of no bytes.
    pub(crate) const fn new() -> Running {
        Running(u32::MAX)
    }

    /// Adds the next bytes.
    pub(crate) fn add(&mut self, bytes: &[u8]) {
        let mut crc = self.0;
        for &byte in bytes {
            let [low, ..] = crc.to_le_bytes();
            crc = (crc >> 8) ^ TABLE[usize::from(low ^ byte)];
        }
        self.0 = crc;
    }

    /// Returns the checksum of all bytes that were added.
    pub(crate) const fn finish(self) -> u32 {
        !self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_in_parts_have_the_checksum_of_the_whole() {
        let bytes: Vec<u8> = (0..=255).cycle().take(1_000).collect();
        for split in [0, 1, 7, 500, 999, 1_000] {
            let mut running = Running::new();
            running.add(&bytes[..split]);
            running.add(&bytes[split..]);
            assert_eq!(running.finish(), crc32(&bytes), "{split}");
        }
    }

    #[test]
    fn known_inputs_have_their_published_checksums() {
        // The check value of the standard, and values that are widely
        // quoted for this checksum.
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"a"), 0xE8B7_BE43);
        assert_eq!(
            crc32(b"The quick brown fox jumps over the lazy dog"),
            0x414F_A339
        );
    }

    #[test]
    fn the_table_starts_with_its_known_entries() {
        assert_eq!(TABLE[0], 0);
        assert_eq!(TABLE[1], 0x7707_3096);
        assert_eq!(TABLE[255], 0x2D02_EF8D);
    }

    #[test]
    fn a_changed_bit_changes_the_checksum() {
        let bytes = [7u8; 64];
        let checksum = crc32(&bytes);
        for position in 0..bytes.len() {
            for bit in 0..8 {
                let mut changed = bytes;
                changed[position] ^= 1 << bit;
                assert_ne!(crc32(&changed), checksum);
            }
        }
    }
}
