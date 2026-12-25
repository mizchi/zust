struct Size(usize);
impl Size {
    fn offsets<'a>(&self, types: impl IntoIterator<Item = &'a u32>) -> Vec<(usize, &'a u32)> {
        types.into_iter().map(|ty| (self.0, ty)).collect()
    }
}
trait Bind {
    fn sizes(&self) -> &Size;
}
struct Worker<'b, B: Bind> {
    bindgen: &'b mut B,
    count: usize,
}
impl<'b, B: Bind> Worker<'b, B> {
    fn write(&mut self, n: usize) {
        self.count += n;
    }
    fn run(&mut self, types: &[u32]) {
        for (offset, ty) in self.bindgen.sizes().offsets(types) {
            self.write(offset + *ty as usize + 2);
        }
    }
}
struct Backend<'a>(&'a Size);
impl Bind for Backend<'_> {
    fn sizes(&self) -> &Size {
        self.0
    }
}
fn main() {
    let mut w = Worker {
        bindgen: &mut Backend(&Size(2)),
        count: 0,
    };
    w.run(&[3u32]);
    println!("{}", w.count);
}
