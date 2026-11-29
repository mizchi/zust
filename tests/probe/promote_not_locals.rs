// What is not promoted (#433): a borrow of a local stays a borrow of it (a write through `&mut` is seen), and each
// `&CELL` of a const with interior mutability is a fresh value of its own, behind another reference too (`&&CELL`, a
// struct literal holding `&CELL`)
use std::cell::Cell;

const CELL: Cell<u32> = Cell::new(1);
const INIT: [u32; 4] = [1, 2, 3, 4];

struct W<'a>(&'a Cell<u32>, u8);

fn twice() -> u32 {
    let c: &&Cell<u32> = &&CELL;
    c.set(c.get() + 10);
    c.get()
}
fn held() -> u32 {
    let x = &W(&CELL, 3);
    x.0.set(x.0.get() + 5);
    x.0.get() + x.1 as u32
}

fn bump(a: &mut [u32; 4]) {
    for x in a.iter_mut() {
        *x += 1;
    }
}
fn first(a: &[u32; 4]) -> u32 {
    a[0]
}

fn main() {
    let mut a = [1u32, 2, 3, 4];
    bump(&mut a);
    bump(&mut a);
    println!("{:?}", a);
    let r = &mut a;
    r[0] = 100;
    println!("{:?} {}", a, first(&a));
    // (a local copied from a const is the local's own: the const is unchanged)
    let mut b = INIT;
    bump(&mut b);
    println!("{:?} {:?}", b, INIT);
    let c = &CELL;
    c.set(10);
    println!("{} {}", c.get(), CELL.get());
    let c2 = &CELL;
    println!("{}", c2.get());
    println!("{} {} {} {}", twice(), twice(), held(), held());
    let mut local = [7u8; 3];
    let p = &mut local;
    p[1] = 8;
    let q = &local;
    println!("{:?}", q);
}
