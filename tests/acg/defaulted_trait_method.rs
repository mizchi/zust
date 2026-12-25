struct Via;
struct Parts;
struct Json<T>(T);
trait FromRequest<S, M = Via> {
    fn read(s: S) -> u32;
}
impl<T, S> FromRequest<S> for Json<T> {
    fn read(_: S) -> u32 {
        std::mem::size_of::<S>() as u32
    }
}
trait FromParts<S> {}
impl<T: FromParts<S>, S> FromRequest<S, Parts> for T {
    fn read(_: S) -> u32 {
        30
    }
}
fn extract<S, M, Last: FromRequest<S, M>>(s: S) -> u32 {
    Last::read(s)
}
struct Header;
impl FromParts<u64> for Header {}
fn main() {
    println!(
        "{} {}",
        extract::<u64, Via, Json<()>>(0),
        extract::<u64, Parts, Header>(0)
    );
}
