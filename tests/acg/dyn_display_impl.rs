// A trait's impl for its own object type: `impl Display for dyn Tr` formats a `Box<dyn Tr>` / `&dyn Tr`, and a
// trait path call in it (`Expected::fmt(self, f)`, serde's pattern) goes through the object's vtable.
use std::fmt::{self, Display};

trait Tr {
    fn n(&self) -> u32;
}
struct A;
impl Tr for A {
    fn n(&self) -> u32 {
        7
    }
}
impl fmt::Display for dyn Tr {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "n={}", self.n())
    }
}
impl fmt::Debug for dyn Tr {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Tr({})", self.n())
    }
}

pub trait Visitor<'de> {
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result;
}
pub trait Expected {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result;
}
impl<'de, T> Expected for T
where
    T: Visitor<'de>,
{
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        self.expecting(formatter)
    }
}
impl Expected for &str {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(self)
    }
}
impl Display for dyn Expected + '_ {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        Expected::fmt(self, formatter)
    }
}
struct V;
impl<'de> Visitor<'de> for V {
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a visitor")
    }
}
fn show(e: &dyn Expected) -> String {
    format!("invalid value, expected {}", e)
}

fn main() {
    let b: Box<dyn Tr> = Box::new(A);
    println!("{}", b);
    let r: &dyn Tr = &A;
    println!("{} {:?}", r, r);
    println!("[{}]", format!("{}", r));
    println!("{}", show(&V));
    println!("{}", show(&"text"));
}
