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
trait Value { type Output; fn value(self) -> Self::Output; }
impl Value for () { type Output = u8; fn value(self) -> u8 { 1 } }
impl Value for &() { type Output = u8; fn value(self) -> u8 { 2 } }

trait Shared { fn shared(&self) -> u8; }
impl Shared for () { fn shared(&self) -> u8 { 3 } }
impl Shared for &() { fn shared(&self) -> u8 { 4 } }

fn by_value<T: Value>(value: T) -> T::Output { value.value() }
fn by_ref<T: Shared>(value: &T) -> u8 { value.shared() }

fn main() {
    let t = Ty("abc".to_string());
    let r = &t;
    println!("{} {} {}", t.span_len(), r.into_token_stream(), t.into_token_stream());
    assert_eq!(by_value(()), 1);
    assert_eq!(by_value(&()), 2);
    assert_eq!(by_ref(&()), 3);
    assert_eq!(by_ref(&&()), 4);
}
