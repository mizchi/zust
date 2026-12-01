// `Cell::from_mut(s).as_slice_of_cells()`: the slice's elements as cells, read and written through shared references
// (miniz_oxide's inflate apply_match)
use std::cell::Cell;
fn copy3(out: &mut [u8], src: usize, dst: usize) {
    let cells = Cell::from_mut(out).as_slice_of_cells();
    if let Some(d) = cells.get(dst..dst + 3) {
        for (k, c) in d.iter().enumerate() {
            c.set(cells[src + k].get());
        }
    }
}
fn main() {
    let mut buf = [1u8, 2, 3, 0, 0, 0, 0];
    copy3(&mut buf, 0, 3);
    let mut n = 5u32;
    let c = Cell::from_mut(&mut n);
    c.set(c.get() + 1);
    println!("{:?} {}", buf, n);
}
