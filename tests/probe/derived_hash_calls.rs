use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

#[derive(Hash)]
struct S(u8);

impl S {
    fn hash<H: Hasher>(&self, state: &mut H) { state.write_u8(99); }
}

fn h<T: Hash>(x: &T) -> u64 {
    let mut state = DefaultHasher::new();
    x.hash(&mut state);
    state.finish()
}

#[derive(Hash)]
enum Choice<T> { Empty, Pair(T, u8), Named { key: T } }

#[derive(Hash)]
#[repr(i16)]
enum Code { First = -3, Second = 12 }

struct Field(u8);

impl Field {
    fn hash<H: Hasher>(&self, state: &mut H) { state.write_u8(99); }
}

impl Hash for Field {
    fn hash<H: Hasher>(&self, state: &mut H) { state.write_u8(self.0); }
}

#[derive(Hash)]
struct Key { first: Field, last: u8 }

#[derive(Hash)]
struct Node<'a> { value: u8, next: Option<&'a Node<'a>> }

struct Trace(u64);

impl Hasher for Trace {
    fn finish(&self) -> u64 { self.0 }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes { self.0 = self.0 * 13 + b as u64; }
    }
    fn write_u8(&mut self, b: u8) { self.0 = self.0 * 11 + b as u64; }
}

fn key() -> Key {
    println!("receiver");
    Key { first: Field(2), last: 7 }
}

fn state(h: &mut Trace) -> &mut Trace {
    println!("state");
    h
}

fn main() {
    let mut s = DefaultHasher::new();
    Hash::hash(&S(1), &mut s);
    println!("{}", s.finish() == h(&S(1)));
    let mut direct = Trace(0);
    S(1).hash(&mut direct);
    println!("{}", direct.finish());

    let empty: Choice<u8> = Choice::Empty;
    let pair = Choice::Pair(4u8, 9);
    let named = Choice::Named { key: 4u8 };
    println!("{} {} {}", h(&empty) == h(&0isize),
             h(&pair) == h(&(1isize, 4u8, 9u8)), h(&named) == h(&(2isize, 4u8)));
    println!("{} {}", h(&Code::First) == h(&-3i16), h(&Code::Second) == h(&12i16));

    let leaf = Node { value: 2, next: None };
    let head = Node { value: 3, next: Some(&leaf) };
    let mut expected = DefaultHasher::new();
    3u8.hash(&mut expected);
    1isize.hash(&mut expected);
    2u8.hash(&mut expected);
    0isize.hash(&mut expected);
    println!("{}", h(&head) == expected.finish());

    let mut __hv = Trace(0);
    Key::hash(&key(), state(&mut __hv));
    println!("{}", __hv.finish());
}
