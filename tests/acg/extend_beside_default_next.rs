// `v.extend(w)` of Vecs beside a trait whose default `next(&self)` every type gets by a blanket impl (quote's
// RepToTokensExt): w is no iterator, so it is `w.into_iter()`
trait RepExt {
    fn next(&self) -> Option<&Self> {
        Some(self)
    }
}
impl<T: ?Sized> RepExt for T {}
struct Msg(u8);
struct Errors {
    messages: Vec<Msg>,
}
impl Errors {
    fn combine(&mut self, another: Errors) {
        self.messages.extend(another.messages);
    }
}
fn main() {
    let mut e = Errors { messages: vec![Msg(1)] };
    e.combine(Errors { messages: vec![Msg(2), Msg(3)] });
    let n: u32 = e.messages.iter().map(|m| m.0 as u32).sum();
    println!("{} {} {}", e.messages.len(), n, 7u8.next().is_some());
}
