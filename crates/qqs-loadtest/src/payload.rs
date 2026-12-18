//! What a simulated owner sends, and how a receiver proves it got every byte.
//!
//! No real crypto runs: a chunk's sealed bytes are plaintext-sized filler plus
//! a fake tag. When verifying, the filler is a per-chunk pseudo-random stream,
//! and both sides fold the SHA-256 of each chunk, in index order, into one
//! file digest. The owner ships its digest in `FILE_DONE`, as the real client
//! ships the encrypted file hash.

use bytes::Bytes;
use qqs_protocol::{ChunkRange, FileId, TAG_LEN};
use sha2::{Digest, Sha256};

pub type Sha256Digest = [u8; 32];

/// One file of a run.
#[derive(Debug, Clone)]
pub struct FilePlan {
    pub file_id: FileId,
    pub size: u64,
    pub chunk_size: u32,
    /// Random content and digests; off, every chunk shares one filler buffer.
    pub verify: bool,
    filler: Bytes,
}

impl FilePlan {
    #[must_use]
    pub fn new(file_id: FileId, size: u64, chunk_size: u32, verify: bool) -> Self {
        let filler = if verify {
            Bytes::new()
        } else {
            Bytes::from(vec![0x5a; chunk_size as usize + TAG_LEN])
        };
        Self {
            file_id,
            size,
            chunk_size,
            verify,
            filler,
        }
    }

    #[must_use]
    pub fn total_chunks(&self) -> u32 {
        u32::try_from(self.size.div_ceil(u64::from(self.chunk_size))).unwrap_or(u32::MAX)
    }

    /// Plaintext bytes in chunk `index`: the last one may be short.
    #[must_use]
    pub fn plain_len(&self, index: u32) -> u64 {
        let start = u64::from(index) * u64::from(self.chunk_size);
        (self.size - start).min(u64::from(self.chunk_size))
    }

    /// The sealed bytes of chunk `index`, the same on every call.
    #[must_use]
    pub fn sealed_chunk(&self, index: u32) -> Bytes {
        let len = self.plain_len(index) as usize + TAG_LEN;
        if !self.verify {
            return self.filler.slice(..len);
        }
        let seed = u64::from_le_bytes(self.file_id.0[..8].try_into().unwrap_or_default());
        let mut state = (seed ^ u64::from(index)).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut bytes = Vec::with_capacity(len + 8);
        while bytes.len() < len {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            bytes.extend_from_slice(&state.to_le_bytes());
        }
        bytes.truncate(len);
        Bytes::from(bytes)
    }
}

/// Which chunks arrived, and their digests when verifying.
#[derive(Debug)]
pub struct ChunkBook {
    digests: Vec<Option<Sha256Digest>>,
    received: u32,
    verify: bool,
}

impl ChunkBook {
    #[must_use]
    pub fn new(plan: &FilePlan) -> Self {
        Self {
            digests: vec![None; plan.total_chunks() as usize],
            received: 0,
            verify: plan.verify,
        }
    }

    /// Records chunk `index`; false if it was a duplicate or out of range.
    pub fn record(&mut self, index: u32, sealed: &[u8]) -> bool {
        let Some(slot) = self.digests.get_mut(index as usize) else {
            return false;
        };
        if slot.is_some() {
            return false;
        }
        *slot = Some(if self.verify {
            Sha256::digest(sealed).into()
        } else {
            [0; 32]
        });
        self.received += 1;
        true
    }

    #[must_use]
    pub fn received(&self) -> u32 {
        self.received
    }

    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.received as usize == self.digests.len()
    }

    /// Missing chunks as sorted, merged half-open ranges.
    #[must_use]
    pub fn missing(&self) -> Vec<ChunkRange> {
        let mut ranges: Vec<ChunkRange> = Vec::new();
        for (index, slot) in (0u32..).zip(&self.digests) {
            if slot.is_some() {
                continue;
            }
            match ranges.last_mut() {
                Some(last) if last[1] == index => last[1] += 1,
                _ => ranges.push([index, index + 1]),
            }
        }
        ranges
    }

    /// The file digest, once every chunk is in.
    #[must_use]
    pub fn file_digest(&self) -> Option<Sha256Digest> {
        let mut file = Sha256::new();
        for digest in &self.digests {
            file.update(digest.as_ref()?);
        }
        Some(file.finalize().into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(verify: bool) -> FilePlan {
        FilePlan::new(FileId([3; 16]), 10, 4, verify)
    }

    #[test]
    fn chunks_are_sized_and_repeatable() {
        let random = plan(true);
        assert_eq!(random.total_chunks(), 3);
        assert_eq!(random.sealed_chunk(2).len(), 2 + TAG_LEN);
        assert_eq!(random.sealed_chunk(1), random.sealed_chunk(1));
        assert_ne!(random.sealed_chunk(0), random.sealed_chunk(1));
        assert_eq!(plan(false).sealed_chunk(0).len(), 4 + TAG_LEN);
    }

    #[test]
    fn missing_ranges_are_merged() {
        let plan = FilePlan::new(FileId([1; 16]), 6, 1, false);
        let mut book = ChunkBook::new(&plan);
        for index in [0, 3] {
            assert!(book.record(index, b""));
        }
        assert!(!book.record(3, b""), "duplicate");
        assert!(!book.record(9, b""), "out of range");
        assert_eq!(book.missing(), vec![[1, 3], [4, 6]]);
        assert_eq!(book.file_digest(), None);
    }

    #[test]
    fn digests_match_only_for_the_same_bytes() {
        let plan = plan(true);
        let fill = |corrupt: bool| {
            let mut book = ChunkBook::new(&plan);
            for index in (0..plan.total_chunks()).rev() {
                let mut bytes = plan.sealed_chunk(index).to_vec();
                if corrupt && index == 1 {
                    bytes[0] ^= 1;
                }
                book.record(index, &bytes);
            }
            book.file_digest()
        };
        assert!(fill(false).is_some());
        assert_eq!(fill(false), fill(false));
        assert_ne!(fill(false), fill(true));
    }
}
