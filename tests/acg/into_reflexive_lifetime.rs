// `impl Into<Range<Cursor<'a>>>` given a `Range<Cursor>` (syn's Error::new_range): std's reflexive From, the types
// compared without lifetimes
use std::ops::Range;
#[derive(Clone, Copy)]
pub struct Cursor<'a> {
    pub p: &'a u8,
}
pub fn new_range<'a>(span: impl Into<Range<Cursor<'a>>>) -> u8 {
    let r: Range<Cursor> = span.into();
    *r.start.p + *r.end.p
}
fn main() {
    let (a, b) = (1u8, 2u8);
    let s = Cursor { p: &a };
    let e = Cursor { p: &b };
    println!("{}", new_range(s..e));
}
