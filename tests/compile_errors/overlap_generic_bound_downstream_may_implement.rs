// (a downstream crate may implement `Encode<Its own>` for u8, so the two impls may overlap)
trait Encode<W> {
    fn enc(&self, w: &mut W);
}
impl<W, T: Encode<W>> Encode<W> for Vec<T> {
    fn enc(&self, w: &mut W) {
        for x in self {
            x.enc(w)
        }
    }
}
impl<W> Encode<W> for Vec<u8> {
    fn enc(&self, _: &mut W) {}
}
fn main() {}
