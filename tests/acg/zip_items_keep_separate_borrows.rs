struct Packet<'a>(&'a [u8]);

fn collect<'a>(chunks: &'a [[u8; 2]]) -> [Packet<'a>; 1] {
    let mut slots = [Packet(&[])];
    for (slot, chunk) in slots.iter_mut().zip(chunks.iter()) {
        *slot = Packet(&chunk[..]);
    }
    assert_eq!(slots.len(), 1);
    slots
}

fn collect_reversed<'a>(chunks: &'a [[u8; 2]]) -> [Packet<'a>; 1] {
    let mut slots = [Packet(&[])];
    for (chunk, slot) in chunks.iter().zip(slots.iter_mut()) {
        *slot = Packet(&chunk[..]);
    }
    assert_eq!(slots.len(), 1);
    slots
}

fn main() {
    let chunks = [[9, 8]];
    assert_eq!(collect(&chunks)[0].0[0], 9);
    assert_eq!(collect_reversed(&chunks)[0].0[1], 8);
}
