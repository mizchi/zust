// A trait's default constant through a struct's own name, `Ident::peek_any` (syn's IdentExt for proc_macro2's Ident)
mod private {
    #[derive(Clone, Copy)]
    pub struct PeekFn;
}
pub struct Ident(pub u8);
pub trait IdentExt: Sized {
    #[allow(non_upper_case_globals)]
    const peek_any: private::PeekFn = private::PeekFn;
    fn unraw(&self) -> u8;
}
impl IdentExt for Ident {
    fn unraw(&self) -> u8 {
        self.0
    }
}
fn take(_p: private::PeekFn) -> u8 {
    5
}
fn main() {
    let i = Ident(3);
    println!("{} {}", take(Ident::peek_any), i.unraw());
}
