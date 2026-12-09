// The borrower is dropped on one path only, so it may still be live at the move
use std::cell::RefCell;
struct Reg { ext: RefCell<u32> }
struct SpanRef<'a> { reg: &'a Reg }
struct ExtMut<'a> { g: std::cell::RefMut<'a, u32> }
impl<'a> SpanRef<'a> {
    fn extensions_mut(&self) -> ExtMut<'_> { ExtMut { g: self.reg.ext.borrow_mut() } }
}
fn run(r: &Reg, x: u32) {
    let span = SpanRef { reg: r };
    let extensions = span.extensions_mut();
    if x > 0 {
        drop(extensions);
    }
    drop(span);
}
fn main() {
    let r = Reg { ext: RefCell::new(0) };
    run(&r, 1);
}
