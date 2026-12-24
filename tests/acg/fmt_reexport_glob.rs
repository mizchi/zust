use std::fmt;
pub struct Dbg<'a>(&'a str);
pub struct Dsp<'a>(&'a str);
mod a {
    pub use std::fmt::Debug;
}
mod c {
    use crate::a::*;
    pub fn go(x: &str, f: &mut std::fmt::Formatter) -> std::fmt::Result { x.fmt(f) }
}
mod b {
    use std::fmt::Display;
    pub fn go(x: &str, f: &mut std::fmt::Formatter) -> std::fmt::Result { x.fmt(f) }
}
impl fmt::Display for Dbg<'_> { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { c::go(self.0, f) } }
impl fmt::Display for Dsp<'_> { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { b::go(self.0, f) } }
fn main() { println!("{} {}", Dbg("x"), Dsp("x")); }
