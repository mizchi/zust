// A borrower moved into `drop` on one path is not live at that path's later
// move of what it borrows, though its drop at scope end stays on the other path
use std::cell::RefCell;
struct Reg { ext: RefCell<u32> }
struct SpanRef<'a> { reg: &'a Reg }
struct ExtMut<'a> { g: std::cell::RefMut<'a, u32> }
impl<'a> SpanRef<'a> {
    fn extensions_mut(&self) -> ExtMut<'_> { ExtMut { g: self.reg.ext.borrow_mut() } }
}
fn one_branch(r: &Reg, x: u32) {
    let span = SpanRef { reg: r };
    let mut extensions = span.extensions_mut();
    *extensions.g += 1;
    if x > 0 {
        drop(extensions);
        drop(span);
    }
}
fn both_branches(r: &Reg, x: u32) {
    let span = SpanRef { reg: r };
    let mut extensions = span.extensions_mut();
    *extensions.g += 10;
    if x > 0 {
        drop(extensions);
        drop(span);
    } else {
        drop(extensions);
        drop(span);
    }
}
fn early_return(r: &Reg, x: u32) -> u32 {
    let span = SpanRef { reg: r };
    let mut extensions = span.extensions_mut();
    *extensions.g += 100;
    if x > 0 {
        drop(extensions);
        let _moved = span;
        return 1;
    }
    0
}
fn main() {
    let r = Reg { ext: RefCell::new(0) };
    one_branch(&r, 1);
    one_branch(&r, 0);
    both_branches(&r, 0);
    println!("{} {}", early_return(&r, 1), early_return(&r, 0));
    println!("{}", r.ext.borrow());
}
