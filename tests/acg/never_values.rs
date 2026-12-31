// `!` as the type of a value that is never there: std gives it the traits of the other primitive types, so that
// `Vec<!>`, `Option<!>` and a derived type with one have them too.
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashSet};
use std::fmt::{Debug, Display};
use std::hash::Hash;

trait Codec {
    type Error: Debug + Display + Clone + Eq + Hash;
    fn decode(&self, x: u8) -> Result<u8, Self::Error>;
}
struct Plain;
impl Codec for Plain {
    type Error = !;
    fn decode(&self, x: u8) -> Result<u8, !> { Ok(x + 1) }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Step { Go(u8), Stop(!) }

fn show<T: Debug + PartialEq + Clone>(t: T) -> String { format!("{:?} {}", t, t == t.clone()) }

fn main() {
    println!("{:?}", Plain.decode(1) == Ok(2));
    println!("{}", show(Vec::<!>::new()));
    println!("{}", show(None::<!>));
    println!("{}", show((1u8, None::<!>)));
    println!("{} {}", show(Step::Go(3)), Step::Go(3).cmp(&Step::Go(4)) == Ordering::Less);
    let mut set = HashSet::new();
    set.insert(None::<!>);
    let ordered: BTreeSet<Result<u8, !>> = Vec::from([Ok(2), Ok(1)]).into_iter().collect();
    println!("{} {:?}", set.len(), ordered);
}
