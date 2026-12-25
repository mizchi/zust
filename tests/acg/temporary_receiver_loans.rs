trait Get {
    fn at(&self, n: usize) -> Option<&u8>;
}
impl Get for Vec<u8> {
    fn at(&self, n: usize) -> Option<&u8> {
        self.get(n)
    }
}
struct Context<'a, 'b, T> {
    inner: &'a mut Vec<u8>,
    resources: &'b T,
}
impl<'a, 'b, T: Get> Context<'a, 'b, T> {
    fn get(&self, at: usize) -> Result<&'b u8, ()> {
        self.resources.at(at).ok_or(())
    }
}
fn build<T: Get>(src: &T) -> Result<Vec<u8>, ()> {
    let mut ret = Vec::new();
    let n = Context {
        inner: &mut ret,
        resources: src,
    }
    .get(0)?;
    ret.push(*n);
    Ok(ret)
}
fn main() {
    println!("{:?}", build(&vec![42u8]));
}
