// A blanket impl's method called on a String: the impl's bounds hold of the String itself, so Self is the String
// (quote's `impl<T: ?Sized + ToTokens> Spanned for T` with `impl ToTokens for String`), not the `str` it derefs to.
// Where they hold only of str, the method is still reached through the deref.
trait Tokens {
    fn tokens(&self) -> String;
}
impl Tokens for String {
    fn tokens(&self) -> String {
        format!("String({self})")
    }
}
trait Spanned {
    fn span(&self) -> String;
}
impl<T: ?Sized + Tokens> Spanned for T {
    fn span(&self) -> String {
        self.tokens()
    }
}
trait OnlyStr {
    fn only(&self) -> usize;
}
impl OnlyStr for str {
    fn only(&self) -> usize {
        self.len()
    }
}
trait Measure {
    fn measure(&self) -> usize;
}
impl<T: ?Sized + OnlyStr> Measure for T {
    fn measure(&self) -> usize {
        self.only() * 10
    }
}
fn main() {
    let s = String::from("abc");
    let r = &s;
    println!("{} {} {}", s.span(), r.span(), Spanned::span(&s));
    println!("{} {}", s.measure(), "hello".measure());
}
