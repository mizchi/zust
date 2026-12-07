use std::ops::{Deref, DerefMut};

struct Items([char; 4]);

impl Deref for Items {
    type Target = [char];
    fn deref(&self) -> &[char] { &self.0 }
}

impl DerefMut for Items {
    fn deref_mut(&mut self) -> &mut [char] { &mut self.0 }
}

fn main() {
    let mut items = Items(['a', '.', 'b', 'c']);
    for label in items.split(|character| *character == '.') {
        println!("{:?}", label);
    }
    for label in items.split_mut(|character| *character == '.') {
        if let Some((last, prior)) = label.split_last_mut() {
            *last = 'x';
            if let Some(first) = prior.get_mut(0) {
                *first = 'y';
            }
        }
    }
    println!("{:?}", items.0);

    let mut parts = [1, 0, 2];
    let mut pieces = parts.split_mut(|value| *value == 0);
    let first = pieces.next().unwrap();
    let last = pieces.next_back().unwrap();
    first[0] = 3;
    last[0] = 4;
    println!("{:?}", pieces.next());
    drop(pieces);
    println!("{:?}", parts);
    println!("{:?}", parts[..0].split_last_mut());
}
