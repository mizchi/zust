// A builtin slice method's result made of references to the elements (`get`, `first`, `split_first`,
// `split_at` of `&[&'data [u8]]`): the references borrow the slice, the elements keep their own regions, so a copied
// element outlives the slice's borrow (object's macho `library(&self.libraries, dylib)`)
trait ReadError<T> {
    fn read_error(self, e: &'static str) -> Result<T, &'static str>;
}
impl<T> ReadError<T> for Option<T> {
    fn read_error(self, e: &'static str) -> Result<T, &'static str> {
        self.ok_or(e)
    }
}
fn library<'data>(libraries: &[&'data [u8]], i: usize) -> Result<&'data [u8], &'static str> {
    libraries.get(i).copied().read_error("bad ordinal")
}
fn first<'data>(l: &[&'data str]) -> Option<&'data str> {
    let x = *l.first()?;
    Some(x)
}
fn head<'b, 'data>(l: &'b [&'data str]) -> Option<&'data str> {
    l.split_first().map(|(a, _)| *a)
}
fn second<'data>(l: &[&'data str]) -> &'data str {
    l.split_at(1).1[0]
}
fn main() {
    let a: &[u8] = b"xy";
    let names = ["ab", "cd"];
    let lib = {
        let v = vec![a];
        library(&v, 0)
    };
    let (f, h, s) = {
        let v = names.to_vec();
        (first(&v), head(&v), second(&v))
    };
    println!("{:?} {:?} {:?} {:?} {}", lib, library(&[a], 3), f, h, s);
}
