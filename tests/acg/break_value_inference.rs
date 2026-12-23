#![allow(unreachable_code)]
#![allow(dangerous_implicit_autorefs)]

trait Consume {
    fn take(self: Box<Self>) -> usize;
}

impl Consume for Box<usize> {
    fn take(self: Box<Box<usize>>) -> usize { **self }
}

struct Tail<T: ?Sized> {
    field: T,
}

fn choose(first: bool) -> [String; 1] {
    loop {
        break if first { break [String::from("a")] } else { ["b".into()] };
    }
}

fn main() {
    let mut empty = Vec::new();
    loop { empty.push(break) }
    let mut constrained = Vec::new();
    loop { constrained.push(break) }
    constrained.push(7u16);
    let x = [1, 2u32];
    let y = [9];
    let z = [];
    let part: &[_] = loop {
        match constrained.len() {
            0 => break &x,
            1 => break &y,
            _ => break &z,
        }
    };
    assert_eq!(part, &[9u32]);
    assert_eq!(choose(true), ["a"]);
    assert_eq!(choose(false), ["b"]);
    let boxes: Box<Box<Box<_>>> = Box::new(Box::new(Box::new(42)));
    let raw: *const Tail<[_]> = &Tail { field: [4, 5u32] };
    let mutable: *mut [_] = &mut [6, 7u16];
    unsafe {
        (*mutable)[0] = 8;
        println!("{} {} {} {}", boxes.take(), (*raw).field[1], (*mutable)[0], (*mutable).len());
    }
}
