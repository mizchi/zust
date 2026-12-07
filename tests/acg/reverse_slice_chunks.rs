use std::slice::{RChunks, RChunksExact, RChunksExactMut, RChunksMut};

fn regular(values: &[u16]) -> RChunks<'_, u16> {
    values.rchunks(3)
}

fn exact(values: &[u16]) -> RChunksExact<'_, u16> {
    values.rchunks_exact(3)
}

fn regular_mut(values: &mut [u16]) -> RChunksMut<'_, u16> {
    values.rchunks_mut(3)
}

fn exact_mut(values: &mut [u16]) -> RChunksExactMut<'_, u16> {
    values.rchunks_exact_mut(3)
}

fn main() {
    let mut values = [1u16, 2, 3, 4, 5, 6, 7, 8];
    let mut plain = regular(&values);
    println!("{:?} {:?} {:?}", plain.size_hint(), plain.next(), plain.next_back());
    println!("{:?} {}", plain.next(), plain.len());
    let mut whole = exact(&values);
    println!("{:?} {:?} {:?}", whole.remainder(), whole.next_back(), whole.next());

    let mut edit = regular_mut(&mut values);
    let head = edit.next_back().unwrap();
    let end = edit.next().unwrap();
    head[1] += 20;
    end[2] += 80;
    let mut edit = exact_mut(&mut values);
    edit.next_back().unwrap()[0] += 30;
    edit.next().unwrap()[1] += 70;
    edit.into_remainder()[0] += 10;
    println!("{values:?}");
    let mut short = values[..2].rchunks_exact(3);
    println!("{:?} {:?}", short.remainder(), short.next());
}
