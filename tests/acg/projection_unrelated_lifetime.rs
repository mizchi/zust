// A lifetime in an unrelated impl must not hide Service<u8>::Response.
trait Service<I> {
    type Response;
}
struct Wrapper<T>(T);
impl<T> Service<u8> for Wrapper<T> {
    type Response = Vec<u32>;
}
impl<'a> Service<u16> for &'a str {
    type Response = ();
}
trait Adapter<I> {
    type Body;
}
impl<T, I, B> Adapter<I> for T
where
    T: Service<I, Response = Vec<B>>,
{
    type Body = B;
}
fn body<S: Adapter<u8, Body = B>, B>(_: S) {
    println!("{}", std::mem::size_of::<B>());
}
fn main() {
    let text = String::from("hello");
    body(Wrapper(text.as_str()));
}
