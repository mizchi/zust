// A by-value trait method of a `&T` in a generic fn, the trait implemented for references and the type overriding
// the method: rustc takes the reference's impl (quote's `self.into_token_stream()` in spanned.rs)
#[derive(Clone, Default, Debug)]
pub struct TS(pub Vec<u32>);
pub trait ToTokens {
    fn to_tokens(&self, out: &mut TS);
    fn to_token_stream(&self) -> TS {
        let mut t = TS::default();
        self.to_tokens(&mut t);
        t
    }
    fn into_token_stream(self) -> TS
    where
        Self: Sized,
    {
        self.to_token_stream()
    }
}
impl<T: ?Sized + ToTokens> ToTokens for &T {
    fn to_tokens(&self, out: &mut TS) {
        (**self).to_tokens(out)
    }
}
impl ToTokens for TS {
    fn to_tokens(&self, out: &mut TS) {
        out.0.extend(self.0.iter().copied())
    }
    fn into_token_stream(self) -> TS {
        TS(vec![99])
    }
}
struct Inner(u32);
impl Inner {
    fn into_token_stream(self) -> TS {
        TS(vec![self.0])
    }
}
fn by_ref<T: ?Sized + ToTokens>(x: &T) -> Vec<u32> {
    x.into_token_stream().0
}
fn by_value<T: ToTokens>(x: T) -> Vec<u32> {
    x.into_token_stream().0
}
fn main() {
    let t = TS(vec![1, 2]);
    println!("{:?} {:?} {:?}", by_ref(&t), by_value(t.clone()), by_value(&t));
    println!("{:?}", Inner(7).into_token_stream().0);
}
