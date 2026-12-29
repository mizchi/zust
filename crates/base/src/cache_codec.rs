//! Short copy records for large, repetitive cache payloads. A reference
//! is always to a completed range. No overlap, no bytewise copy loop.


// Most lengths and backwards distances fit in four bytes together.
// The largest value in each field introduces a full u32 after the header.
fn record(out: &mut Vec<u8>, bytes: &[u8], distance: usize, len: usize) {
    out.push(bytes.len().min(255) as u8);
    out.push(len.min(255) as u8);
    out.extend_from_slice(&(distance.min(65535) as u16).to_le_bytes());
    for (v, bound) in [(bytes.len(), 255), (len, 255), (distance, 65535)] {
        if v >= bound { out.extend_from_slice(&(v as u32).to_le_bytes()); }
    }
    out.extend_from_slice(bytes);
}

/// Long matches minimize the number of copies when reading a large
/// native object. For front-end tables, favor denser storage instead.
/// A record takes about 70 instructions to read, what copying a few
/// kilobytes of raw bytes does.
pub fn pack_object(out: &mut Vec<u8>, input: &[u8]) {
    encode_once::<48>(out, input)
}

/// Prefer longer matches in the body cache to bound decoding work
/// while keeping more run lengths than in the object-only format.
pub fn pack_bodies(out: &mut Vec<u8>, input: &[u8]) {
    // For body edits, bound the extra decode to at most a quarter of the original.
    encode::<20, 4>(out, input)
}

pub fn pack(out: &mut Vec<u8>, input: &[u8]) {
    encode::<8, 2>(out, input)
}

// Copy records for many similarly shaped functions often repeat in
// turn. Try a second pass only on large, already compressible tables.
// A sentinel distinguishes the two layers from existing single layers.
const TWICE: [u8; 4] = u32::MAX.to_le_bytes();

fn encode<const MIN: usize, const RATIO: usize>(out: &mut Vec<u8>, input: &[u8]) {
    let start = out.len();
    encode_once::<MIN>(out, input);
    let first = &out[start..];
    if first.len() >= 8192 && first.len() <= input.len() / RATIO {
        let mut second = Vec::with_capacity(first.len());
        encode_once::<8>(&mut second, first);
        if second.len() + 4 <= first.len() - first.len() / 8 {
            out.truncate(start);
            out.extend_from_slice(&TWICE);
            out.extend_from_slice(&second);
        }
    }
}

fn encode_once<const MIN: usize>(out: &mut Vec<u8>, input: &[u8]) {
    let size = u32::try_from(input.len()).expect("bounded cache payload");
    out.extend_from_slice(&size.to_le_bytes());
    let start = out.len();
    let mut previous = vec![u32::MAX; 1 << 16];
    let mut at = 0;
    let mut raw = 0;
    while at + MIN <= input.len() {
        let word = &input[at..at + 8];
        let key = u64::from_le_bytes(word.try_into().unwrap()).wrapping_mul(0x9e3779b97f4a7c15);
        let slot = &mut previous[(key >> 48) as usize];
        let from = *slot as usize;
        if from < at && at - from < MIN {
            at += 1;
            continue;
        }
        *slot = at as u32;
        if from == u32::MAX as usize || &input[from..from + 8] != word {
            at += 1;
            continue;
        }
        let max = (at - from).min(input.len() - at);
        let mut len = 8;
        while len + 8 <= max && input[at + len..at + len + 8] == input[from + len..from + len + 8] {
            len += 8;
        }
        while len < max && input[at + len] == input[from + len] {
            len += 1;
        }
        if len < MIN {
            at += 1;
            continue;
        }
        // A repeated byte or short pattern can match at exactly the
        // distance of its preceding block. Keep the earlier source so
        // subsequent copies can double in size without overlap.
        if len == at - from && len < 65536 {
            *slot = from as u32;
        }
        record(out, &input[raw..at], at - from, len);
        at += len;
        raw = at;
    }
    if raw < input.len() { record(out, &input[raw..], 0, 0); }
    if out.len() - start >= input.len() {
        out.truncate(start);
        out.extend_from_slice(input);
    }
}

/// The caller supplies a bound independent of the stored output size.
pub fn unpack(data: &[u8], max: usize) -> Option<Vec<u8>> {
    if let Some(outer) = data.strip_prefix(&TWICE) {
        let inner = decode(outer, max / 2)?;
        return decode(&inner, max);
    }
    decode(data, max)
}

fn decode(data: &[u8], max: usize) -> Option<Vec<u8>> {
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
        let (head, mut rest) = data.split_at_checked(4)?;
        let mut full = |n: usize, limit: usize| -> Option<usize> {
            if n < limit { return Some(n); }
            let (value, tail) = rest.split_at_checked(4)?;
            rest = tail;
            Some(u32::from_le_bytes(value.try_into().ok()?) as usize)
        };
        let literals = full(head[0] as usize, 255)?;
        let len = full(head[1] as usize, 255)?;
        let distance = full(u16::from_le_bytes(head[2..].try_into().ok()?) as usize, 65535)?;
        if literals > size - out.len() { return None; }
        let (bytes, rest) = rest.split_at_checked(literals)?;
        data = rest;
        out.extend_from_slice(bytes);
        if len > size - out.len() || len > distance { return None; }
        let from = out.len().checked_sub(distance)?;
        out.extend_from_within(from..from + len);
    }
    (out.len() == size).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    const MAX_RUN: usize = u16::MAX as usize;

    #[test]
    fn repeated_records_have_two_bounded_layers() {
        let mut data = Vec::new();
        for i in 0..9000u32 {
            data.extend_from_slice(&i.to_le_bytes());
            data.extend_from_slice(&[b'x'; 88]);
        }
        let mut packed = vec![];
        pack(&mut packed, &data);
        assert!(packed.starts_with(&TWICE));
        assert_eq!(unpack(&packed, data.len()).unwrap(), data);
        assert!(unpack(&packed, data.len() - 1).is_none());
        assert!(unpack(&packed[..packed.len() - 1], data.len()).is_none());
        let mut extra = TWICE.to_vec();
        encode_once::<8>(&mut extra, &packed);
        assert!(unpack(&extra, data.len()).is_none());
    }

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
                for write in [pack, pack_object, pack_bodies] {
                    let mut packed = vec![7; 10];
                    write(&mut packed, &input);
                    assert!(packed.len() <= 14 + n);
                    assert_eq!(&packed[..10], &[7; 10]);
                    assert_eq!(unpack(&packed[10..], n).unwrap(), input);
                    if n != 0 {
                        assert!(unpack(&packed[10..], n - 1).is_none());
                    }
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
