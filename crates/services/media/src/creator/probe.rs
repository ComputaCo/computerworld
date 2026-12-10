//! What a platform reads out of a delivered file without keeping it: the picture's size,
//! frame count and running time from the APNG container, and the sound's fingerprint.
//!
//! The fingerprint is the matching half of a Content ID-style system. A delivered sound
//! is cut into aligned blocks of [`BLOCK`] samples and each block hashed; only those
//! hashes are kept. A reference work is hashed at *every* sample offset with a rolling
//! hash when it is checked, so a block of the upload that carries the work's samples
//! unchanged is found wherever in the work it came from. A run of blocks agreeing on one
//! alignment is a match. Mixing another sound over the work, changing its gain or its
//! rate changes the samples and the match is lost, as it would be for a naive matcher;
//! a cut that lays the licensed track in at full level is found.
use cw_video::{apng, wav};
use std::collections::{BTreeMap, HashMap};

/// Samples per fingerprint block.
pub const BLOCK: usize = 2048;
const BASE: u64 = 0x0000_0100_0000_01b3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub duration_ms: u64,
}

fn be32(d: &[u8], at: usize) -> Result<u32, String> {
    d.get(at..at + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| "truncated PNG chunk".into())
}
fn be16(d: &[u8], at: usize) -> Result<u16, String> {
    d.get(at..at + 2)
        .map(|b| u16::from_be_bytes([b[0], b[1]]))
        .ok_or_else(|| "truncated PNG chunk".into())
}

/// Reads the container's headers only: no frame is decoded.
pub fn picture(bytes: &[u8]) -> Result<Picture, String> {
    let chunks = apng::chunks(bytes)?;
    let ihdr = chunks
        .iter()
        .find(|c| &c.kind == b"IHDR")
        .ok_or("the file has no image header")?;
    let (width, height) = (be32(ihdr.data, 0)?, be32(ihdr.data, 4)?);
    let mut frames = 0u32;
    let mut duration_ms = 0u64;
    for c in chunks.iter().filter(|c| &c.kind == b"fcTL") {
        frames += 1;
        let num = u64::from(be16(c.data, 20)?);
        let den = match be16(c.data, 22)? {
            0 => 100,
            d => u64::from(d),
        };
        duration_ms += num * 1000 / den;
    }
    if frames == 0 {
        return Err("the file is a still image, not a video".into());
    }
    Ok(Picture {
        width,
        height,
        frames,
        duration_ms,
    })
}

/// The decoded sound: mono samples at a rate.
pub fn sound(bytes: &[u8]) -> Result<wav::Pcm, String> {
    wav::decode(bytes)
}

fn value(s: i16) -> u64 {
    u64::from(s as u16) + 1
}
fn power(n: usize) -> u64 {
    (0..n).fold(1u64, |p, _| p.wrapping_mul(BASE))
}
fn window(samples: &[i16]) -> u64 {
    samples
        .iter()
        .fold(0u64, |h, s| h.wrapping_mul(BASE).wrapping_add(value(*s)))
}

/// The hashes of the sound's aligned blocks: what an upload keeps of its audio.
pub fn blocks(samples: &[i16]) -> Vec<u64> {
    samples
        .as_chunks::<BLOCK>()
        .0
        .iter()
        .map(|b| window(b))
        .collect()
}

/// A run of an upload's blocks found in a reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The first matching block of the upload, and how many matched on this alignment.
    pub first_block: usize,
    pub last_block: usize,
    pub blocks: usize,
    /// Where in the reference the first matching block starts, in samples.
    pub reference_at: usize,
}

/// Every sample offset of the reference hashed and looked up among the upload's blocks;
/// the alignment with the most hits wins, ties to the earliest.
pub fn scan(reference: &[i16], upload: &[u64]) -> Option<Found> {
    if reference.len() < BLOCK || upload.is_empty() {
        return None;
    }
    let mut index: HashMap<u64, Vec<usize>> = HashMap::new();
    for (i, h) in upload.iter().enumerate() {
        index.entry(*h).or_default().push(i);
    }
    let top = power(BLOCK - 1);
    let mut h = window(&reference[..BLOCK]);
    // alignment (upload sample - reference sample) -> (hits, first block, last block, reference at)
    let mut runs: BTreeMap<i64, (usize, usize, usize, usize)> = BTreeMap::new();
    let mut at = 0usize;
    loop {
        if let Some(hits) = index.get(&h) {
            for &b in hits {
                let align = (b * BLOCK) as i64 - at as i64;
                let e = runs.entry(align).or_insert((0, b, b, at));
                e.0 += 1;
                if b < e.1 {
                    e.1 = b;
                    e.3 = at;
                }
                e.2 = e.2.max(b);
            }
        }
        if at + BLOCK >= reference.len() {
            break;
        }
        h = h
            .wrapping_sub(value(reference[at]).wrapping_mul(top))
            .wrapping_mul(BASE)
            .wrapping_add(value(reference[at + BLOCK]));
        at += 1;
    }
    runs.into_iter()
        .max_by(|a, b| a.1 .0.cmp(&b.1 .0).then(b.0.cmp(&a.0)))
        .map(|(_, (n, first, last, reference_at))| Found {
            first_block: first,
            last_block: last,
            blocks: n,
            reference_at,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(n: usize, seed: u32) -> Vec<i16> {
        let mut x = seed;
        (0..n)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (x >> 16) as i16
            })
            .collect()
    }
    #[test]
    fn a_track_laid_in_anywhere_is_found_and_a_different_one_is_not() {
        let work = tone(BLOCK * 20, 7);
        let mut cut = tone(1234, 99);
        cut.extend_from_slice(&work[3000..3000 + BLOCK * 8]);
        cut.extend(tone(BLOCK * 3, 5));
        let found = scan(&work, &blocks(&cut)).expect("the work is in the cut");
        assert!(found.blocks >= 6, "{found:?}");
        let other = tone(BLOCK * 20, 8);
        assert!(scan(&other, &blocks(&cut)).is_none_or(|f| f.blocks == 0));
        // A gain change is a different sound to this matcher.
        let quiet: Vec<i16> = cut.iter().map(|s| s / 2).collect();
        assert!(scan(&work, &blocks(&quiet)).is_none());
    }
    #[test]
    fn a_picture_is_read_from_its_headers() {
        let frames: Vec<cw_raster::Canvas> = (0..6)
            .map(|_| cw_raster::Canvas::filled(32, 18, [1, 2, 3, 255]))
            .collect();
        let bytes = apng::encode(&frames, 12).unwrap();
        let p = picture(&bytes).unwrap();
        assert_eq!(
            (p.width, p.height, p.frames, p.duration_ms),
            (32, 18, 6, 498)
        );
        assert!(picture(b"not a png").is_err());
    }
}
