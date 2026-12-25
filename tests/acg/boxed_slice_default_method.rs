trait Edit<T> {
    fn write(&mut self, value: T) { self.replace_first(value); }
    fn replace_first(&mut self, value: T);
}
impl<T> Edit<T> for [T] {
    fn replace_first(&mut self, value: T) { self[0] = value; }
}
fn main() {
    let mut data = vec![1, 2].into_boxed_slice();
    data.write(3);
    println!("{}", data[0]);
    let r = &mut data;
    r.write(4);
    println!("{}", r[0]);
}
