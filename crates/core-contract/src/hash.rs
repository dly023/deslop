//! Deterministic non-cryptographic FNV-1a-64 hashing for change detection and case IDs.

/// Computes lowercase 16-hex FNV-1a-64 digest for `data`.
#[must_use]
pub fn fnv1a_64_hex(data: &[u8]) -> String {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;

    let mut hash = OFFSET_BASIS;
    for &byte in data {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(PRIME);
    }
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv1a_known_vectors() {
        assert_eq!(fnv1a_64_hex(b""), "cbf29ce484222325");
        assert_eq!(fnv1a_64_hex(b"hello"), "a430d84680aabd0b");
    }
}
