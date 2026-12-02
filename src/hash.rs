//! File hashes: sha1/sha512 for Modrinth, murmur2 fingerprints for CurseForge.

use crate::model::Hashes;
use sha1::{Digest, Sha1};
use sha2::Sha512;

pub fn sha1(bytes: &[u8]) -> String {
    hex::encode(Sha1::digest(bytes))
}

pub fn sha512(bytes: &[u8]) -> String {
    hex::encode(Sha512::digest(bytes))
}

pub fn all(bytes: &[u8]) -> Hashes {
    Hashes {
        sha1: Some(sha1(bytes)),
        sha512: Some(sha512(bytes)),
        murmur2: Some(curseforge_fingerprint(bytes)),
    }
}

/// CurseForge fingerprint: MurmurHash2 (32 bit, seed 1) over the file with
/// tab, LF, CR and space bytes removed.
pub fn curseforge_fingerprint(bytes: &[u8]) -> u32 {
    let filtered: Vec<u8> = bytes
        .iter()
        .copied()
        .filter(|b| !matches!(b, 9 | 10 | 13 | 32))
        .collect();
    murmur2(&filtered, 1)
}

pub fn murmur2(data: &[u8], seed: u32) -> u32 {
    const M: u32 = 0x5bd1_e995;
    const R: u32 = 24;
    let len = data.len() as u32;
    let mut h: u32 = seed ^ len;
    let (chunks, rest) = data.as_chunks::<4>();
    for c in chunks {
        let mut k = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
        k = k.wrapping_mul(M);
        k ^= k >> R;
        k = k.wrapping_mul(M);
        h = h.wrapping_mul(M);
        h ^= k;
    }
    match rest.len() {
        3 => {
            h ^= (rest[2] as u32) << 16;
            h ^= (rest[1] as u32) << 8;
            h ^= rest[0] as u32;
            h = h.wrapping_mul(M);
        }
        2 => {
            h ^= (rest[1] as u32) << 8;
            h ^= rest[0] as u32;
            h = h.wrapping_mul(M);
        }
        1 => {
            h ^= rest[0] as u32;
            h = h.wrapping_mul(M);
        }
        _ => {}
    }
    h ^= h >> 13;
    h = h.wrapping_mul(M);
    h ^= h >> 15;
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn murmur2_reference_values() {
        // Checked against a separate PowerShell implementation, which in turn
        // reproduces the SMHasher verification value below.
        assert_eq!(murmur2(b"", 0), 0);
        assert_eq!(murmur2(b"", 1), 0x5bd15e36);
        assert_eq!(murmur2(b"a", 0x9747b28c), 0xa2d0b27c);
        assert_eq!(murmur2(b"Hello, world!", 0x9747b28c), 0xbeba9b12);
        assert_eq!(murmur2(b"hello", 1), 0xa631918e);
        assert_eq!(murmur2(b"abc", 1), 0x60a4fcc1);
        assert_eq!(
            murmur2(b"The quick brown fox jumps over the lazy dog", 1),
            0x1e1049e7
        );
    }

    /// SMHasher's self-test: hash keys {}, {0}, {0,1}.. with seed 256-n, then
    /// hash the concatenated results with seed 0. MurmurHash2 must give 0x27864C1E.
    #[test]
    fn murmur2_smhasher_verification() {
        let mut all = Vec::with_capacity(1024);
        let key: Vec<u8> = (0..=255u8).collect();
        for n in 0..256usize {
            all.extend_from_slice(&murmur2(&key[..n], 256 - n as u32).to_le_bytes());
        }
        assert_eq!(murmur2(&all, 0), 0x27864c1e);
    }

    #[test]
    fn fingerprint_ignores_whitespace() {
        assert_eq!(
            curseforge_fingerprint(b"a b\tc\r\nd"),
            curseforge_fingerprint(b"abcd")
        );
    }
}
