//! Small copy records for large, repetitive cache payloads. The decoded
//! size and offsets are checked before each operation. Each copy reads
//! only a completed range, so the decoder never needs a byte-wise loop.
const MAX_RUN: usize = u16::MAX as usize;
const HEADER: usize = 8;

fn record(out: &mut Vec<u8>, bytes: &[u8], from: usize, len: usize) {
    out.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
    out.extend_from_slice(&(len as u16).to_le_bytes());
    out.extend_from_slice(&(from as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

/// Write a size and the payload. Equal stored and decoded lengths denote
/// an uncompressed copy. No part of the table is saved across payloads.
pub(crate) fn pack(out: &mut Vec<u8>, input: &[u8]) {
    let size = u32::try_from(input.len()).expect("bounded cache payload");
    out.extend_from_slice(&size.to_le_bytes());
    let start = out.len();
    let mut previous = vec![u32::MAX; 1 << 16];
    let mut at = 0;
    let mut raw = 0;
    while at + 8 <= input.len() {
        if at - raw == MAX_RUN {
            record(out, &input[raw..at], 0, 0);
            raw = at;
        }
        let word = &input[at..at + 8];
        let key = u64::from_le_bytes(word.try_into().unwrap()).wrapping_mul(0x9e3779b97f4a7c15);
        let slot = &mut previous[(key >> 48) as usize];
        let from = *slot as usize;
        // Retain a possible match until a whole run can be copied
        // without overlap, including for a constant byte sequence.
        if from < at && at - from < 32 {
            at += 1;
            continue;
        }
        *slot = at as u32;
        if from == u32::MAX as usize || &input[from..from + 8] != word {
            at += 1;
            continue;
        }
        let max = MAX_RUN.min(at - from).min(input.len() - at);
        let mut len = 8;
        while len + 8 <= max && input[at + len..at + len + 8] == input[from + len..from + len + 8] {
            len += 8;
        }
        while len < max && input[at + len] == input[from + len] {
            len += 1;
        }
        // Each record does two range checks and two copies on every
        // cache hit. Keep short matches in the adjacent literal run.
        if len < 32 {
            at += 1;
            continue;
        }
        record(out, &input[raw..at], from, len);
        at += len;
        raw = at;
    }
    for tail in input[raw..].chunks(MAX_RUN) {
        record(out, tail, 0, 0);
    }
    if out.len() - start >= input.len() {
        out.truncate(start);
        out.extend_from_slice(input);
    }
}

pub(crate) fn unpack(data: &[u8], max: usize) -> Option<Vec<u8>> {
    let (size, mut data) = data.split_at_checked(4)?;
    let size = u32::from_le_bytes(size.try_into().ok()?) as usize;
    if size > max || data.len() > size {
        return None;
    }
    if size == data.len() {
        return Some(data.to_vec());
    }
    let mut out = Vec::with_capacity(size);
    while !data.is_empty() {
        let (head, rest) = data.split_at_checked(HEADER)?;
        let literals = u16::from_le_bytes(head[..2].try_into().ok()?) as usize;
        let len = u16::from_le_bytes(head[2..4].try_into().ok()?) as usize;
        let from = u32::from_le_bytes(head[4..].try_into().ok()?) as usize;
        if literals + len > size - out.len() {
            return None;
        }
        let (bytes, rest) = rest.split_at_checked(literals)?;
        out.extend_from_slice(bytes);
        let end = from.checked_add(len)?;
        if end > out.len() {
            return None;
        }
        out.extend_from_within(from..end);
        data = rest;
    }
    (out.len() == size).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_records_round_trip_and_respect_bounds() {
        let mut random = 2175u32;
        for n in [0, 1, 7, 8, 17, 4096, MAX_RUN, MAX_RUN + 7, MAX_RUN * 3] {
            let noisy: Vec<_> = (0..n)
                .map(|_| {
                    random = random.wrapping_mul(1664525).wrapping_add(1013904223);
                    (random >> 24) as u8
                })
                .collect();
            for input in [noisy, vec![0; n], (0..n).map(|i| (i % 23) as u8).collect()] {
                let mut packed = vec![7; 10];
                pack(&mut packed, &input);
                assert!(packed.len() <= 14 + n);
                assert_eq!(&packed[..10], &[7; 10]);
                assert_eq!(unpack(&packed[10..], n).unwrap(), input);
                if n != 0 {
                    assert!(unpack(&packed[10..], n - 1).is_none());
                }
            }
        }
    }

    #[test]
    fn invalid_copy_ranges_fail_without_reading_unwritten_bytes() {
        let mut packed = 128u32.to_le_bytes().to_vec();
        for (from, len) in [(0, 9), (1, 8), (u32::MAX as usize, 0), (0, 121)] {
            packed.truncate(4);
            record(&mut packed, b"abcdefgh", from, len);
            assert!(unpack(&packed, 128).is_none());
        }
        packed.clear();
        pack(&mut packed, &vec![0; 2048]);
        assert!(packed.len() < 2048);
        for i in 0..packed.len() {
            assert!(unpack(&packed[..i], 2048).is_none());
        }
    }
}
