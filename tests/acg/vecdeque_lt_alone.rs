// VecDeque and LinkedList values compared with `<`, `>` and `<=` alone, in a program that names no other word that
// brings the comparison glue: they order by their elements, whichever buffer was allocated first
use std::collections::{LinkedList, VecDeque};

fn main() {
    let mut d: VecDeque<u8> = VecDeque::new();
    d.push_back(3);
    let mut c: VecDeque<u8> = VecDeque::new();
    c.push_back(5);
    let mut e: VecDeque<u8> = VecDeque::new();
    e.push_back(1);
    let mut f: VecDeque<u8> = VecDeque::new();
    f.push_back(2);
    let mut l: LinkedList<u8> = LinkedList::new();
    l.push_back(5);
    let mut k: LinkedList<u8> = LinkedList::new();
    k.push_back(3);
    let mut x = 0;
    if c < d {
        x |= 1;
    }
    if d < c {
        x |= 2;
    }
    if e < f {
        x |= 4;
    }
    if f > e {
        x |= 8;
    }
    if c <= d {
        x |= 16;
    }
    if l < k {
        x |= 32;
    }
    if k < l {
        x |= 64;
    }
    std::process::exit(x);
}
