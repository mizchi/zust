// A value of a type with the program's IntoIterator impl where a prelude fn takes `I: Iterator` for std's
// `I: IntoIterator`: proc-macro2's `f.debug_list().entries(self.clone())` of a TokenStream, `v.extend(ts)`, `a.zip(ts)`.
// The value moves into its into_iter, and what it does not yield is dropped
use std::fmt;

#[derive(Clone)]
struct Ts {
    v: Vec<String>,
}

impl IntoIterator for Ts {
    type Item = String;
    type IntoIter = std::vec::IntoIter<String>;
    fn into_iter(self) -> Self::IntoIter {
        self.v.into_iter()
    }
}

impl fmt::Debug for Ts {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("Ts ")?;
        f.debug_list().entries(self.clone()).finish()
    }
}

fn main() {
    let t = Ts { v: vec![String::from("a"), String::from("b")] };
    println!("{:?}", t);
    let mut w = vec![String::from("z")];
    w.extend(t.clone());
    println!("{:?}", w);
    let z: Vec<(u8, String)> = [1u8, 2, 3].iter().copied().zip(t.clone()).collect();
    println!("{:?}", z);
    let c: Vec<String> = t.clone().into_iter().chain(t).collect();
    println!("{:?}", c);
}
