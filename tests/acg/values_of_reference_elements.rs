// What a loop over references by value copies or clones: `copied` reads what a reference is of, `cloned` calls `Clone`'s
// method and not one of the type's own that is named like it. And a slice of a new array only reads what the array's parts
// dereference, and a bound on a tuple of one is not one on what it holds

use std::ops::{Deref, DerefMut};

struct Counted(u8);

impl Copy for Counted {}

impl Clone for Counted {
    fn clone(&self) -> Counted {
        println!("clone of {}", self.0);
        Counted(9)
    }
}

struct Named(u8);

impl Named {
    fn clone(&self) -> u8 {
        7
    }
}

impl Clone for Named {
    fn clone(&self) -> Named {
        Named(self.0 + 1)
    }
}

struct Guard(u8);

impl Deref for Guard {
    type Target = u8;
    fn deref(&self) -> &u8 {
        println!("deref");
        &self.0
    }
}

impl DerefMut for Guard {
    fn deref_mut(&mut self) -> &mut u8 {
        println!("deref_mut");
        &mut self.0
    }
}

struct Row([u8; 3]);

impl Deref for Row {
    type Target = [u8; 3];
    fn deref(&self) -> &[u8; 3] {
        println!("row");
        &self.0
    }
}

impl DerefMut for Row {
    fn deref_mut(&mut self) -> &mut [u8; 3] {
        println!("row_mut");
        &mut self.0
    }
}

fn array(first: u8) -> [u8; 3] {
    [first, 1, 2]
}

fn row(first: u8) -> Row {
    Row(array(first))
}

trait Sum {
    fn sum(&self) -> u8;
}

impl Sum for (u8,) {
    fn sum(&self) -> u8 {
        self.0
    }
}

struct One<T>(T);

impl<T: Copy> One<T>
where
    (T,): Sum,
{
    fn sum(&self) -> u8 {
        (self.0,).sum()
    }
}

fn main() {
    let value = Counted(1);
    for x in vec![&value].into_iter().copied() {
        println!("{}", x.0);
    }
    for x in vec![&value].into_iter().cloned() {
        println!("{}", x.0);
    }
    for x in [Counted(2)].iter().copied() {
        println!("{}", x.0);
    }

    let named = Named(1);
    println!("{}", named.clone());
    for x in vec![&named].into_iter().cloned() {
        println!("{}", x.0);
    }
    for x in [Named(3)].iter().cloned() {
        println!("{}", x.0);
    }

    let text = String::from("a");
    let word = &text;
    for x in vec![&word, &word].into_iter().copied() {
        let y: &String = x;
        println!("{}", y);
    }
    let mut numbers = [1u8, 2];
    for x in vec![&numbers[0], &numbers[1]].into_iter().copied() {
        println!("{}", x);
    }
    numbers[0] = 2;
    println!("{:?}", numbers);

    let guard = Guard(1);
    let parts = &mut [*guard, 5][..];
    parts[0] += 1;
    println!("{:?}", parts);
    for x in array(*guard)[..2].iter_mut() {
        *x += 1;
        println!("{}", x);
    }
    for x in row(*guard)[..2].iter_mut() {
        *x += 1;
        println!("{}", x);
    }
    let mut last = row(3);
    last[..][1..].sort_by(|a, b| b.cmp(a));
    println!("{:?}", last.0);

    println!("{}", One(5u8).sum());
}
