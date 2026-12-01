// Display of Wrapping / Saturating: the value's, with the spec's width (std's)
use std::num::{Saturating, Wrapping};
fn main() { let w = Wrapping(250u8) + Wrapping(10); let s = Saturating(250u8) + Saturating(10); println!("{} {} {:?} {:>5}|", w, s, w, Wrapping(-3i32)); }
