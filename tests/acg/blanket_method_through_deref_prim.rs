// `w.next()` of a `W<u8>` that derefs to a u8, with `impl<T: ToTokens + ?Sized> Ext for T`: W is no ToTokens
// (its trait's only blanket impls are for references), so the method is the u8's, through the deref
use std::ops::Deref;
pub trait ToTokens {
    fn to_tokens(&self, out: &mut String);
}
impl<T: ?Sized + ToTokens> ToTokens for &T {
    fn to_tokens(&self, out: &mut String) {
        (**self).to_tokens(out)
    }
}
impl<T: ?Sized + ToTokens> ToTokens for Box<T> {
    fn to_tokens(&self, out: &mut String) {
        (**self).to_tokens(out)
    }
}
impl ToTokens for u8 {
    fn to_tokens(&self, out: &mut String) {
        out.push_str(&self.to_string())
    }
}
pub struct W<T: ?Sized>(Box<T>);
impl<T: ?Sized> Deref for W<T> {
    type Target = T;
    fn deref(&self) -> &T { &self.0 }
}
pub trait Ext {
    fn next(&self) -> Option<&Self> {
        Some(self)
    }
}
impl<T: ToTokens + ?Sized> Ext for T {}
fn main() {
    let w: W<u8> = W(Box::new(3u8));
    let r: Option<&u8> = w.next();
    let mut s = String::new();
    r.unwrap().to_tokens(&mut s);
    println!("{}", s);
}
