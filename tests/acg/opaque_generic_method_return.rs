use std::ops::RangeInclusive;

struct Mapped<U> {
    value: U,
    range: RangeInclusive<u32>,
}

struct Trie<T>(T);

impl<T: Copy> Trie<T> {
    fn ranges<'a, U: Eq + 'a>(&'a self, mut map: impl FnMut(T) -> U + Copy + 'a) -> impl Iterator<Item = Mapped<U>> + 'a {
        std::iter::once(Mapped { value: map(self.0), range: 31..=33 })
    }
}

enum Backend<T> {
    Trie(Trie<T>),
}

impl<T: Copy> Backend<T> {
    fn ranges<'a, U: Eq + 'a>(&'a self, map: impl FnMut(T) -> U + Copy + 'a) -> impl Iterator<Item = Mapped<U>> + 'a {
        match *self {
            Self::Trie(ref trie) => trie.ranges(map),
        }
    }
}

#[derive(Clone, Copy)]
struct Group(u32);

impl Group {
    fn contains(self, value: u32) -> bool {
        self.0 == value
    }
}

struct View<'a, T>(&'a Backend<T>);

impl<'a> View<'a, u32> {
    fn ranges(self, group: Group) -> impl Iterator<Item = RangeInclusive<u32>> + 'a {
        self.0.ranges(move |value| group.contains(value)).filter(|entry| entry.value).map(|entry| entry.range)
    }
}

fn main() {
    let backend = Backend::Trie(Trie(31));
    println!("{:?} {:?}", View(&backend).ranges(Group(31)).next(), View(&backend).ranges(Group(37)).next());
}
