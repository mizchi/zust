trait Dispatch: Sized {
    fn get() -> &'static (dyn Fn(&[Self], &mut [Self]) + Send + Sync);
}
impl Dispatch for u8 {
    fn get() -> &'static (dyn Fn(&[Self], &mut [Self]) + Send + Sync) {
        &|x: &[u8], y: &mut [u8]| {
            y[0] = x[0] + 2;
        }
    }
}
fn main() {
    let f: &(dyn Fn(&[u8], &mut [u8]) + Send + Sync) = u8::get();
    let mut out = [0];
    f(&[3], &mut out);
    println!("{}", out[0]);
}
