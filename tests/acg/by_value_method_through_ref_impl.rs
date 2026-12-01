// `self.into_token_stream()` with `self: &T`, a by-value default of a trait with `impl<T: ?Sized + ToTokens>
// ToTokens for &T`: the reference itself is Self, no move out of it (quote's spanned.rs)
pub trait ToTokens {
    fn to_tokens(&self, out: &mut String);
    fn into_token_stream(self) -> String
    where
        Self: Sized,
    {
        let mut s = String::new();
        self.to_tokens(&mut s);
        s
    }
}
impl<T: ?Sized + ToTokens> ToTokens for &T {
    fn to_tokens(&self, out: &mut String) {
        (**self).to_tokens(out)
    }
}
pub struct Ty(pub String);
impl ToTokens for Ty {
    fn to_tokens(&self, out: &mut String) {
        out.push_str(&self.0)
    }
}
pub trait Spanned {
    fn span_len(&self) -> usize;
}
impl<T: ?Sized + ToTokens> Spanned for T {
    fn span_len(&self) -> usize {
        self.into_token_stream().len()
    }
}
fn main() {
    let t = Ty("abc".to_string());
    let r = &t;
    println!("{} {} {}", t.span_len(), r.into_token_stream(), t.into_token_stream());
}
