fn budget<R>(f: impl FnOnce() -> R) -> R {
    f()
}
trait Step {
    type Output;
    fn step(&mut self, cx: &mut Cx) -> Option<Self::Output>;
}
struct Cx<'a>(&'a str);
struct Named(u32);
impl Step for Named {
    type Output = &'static str;
    fn step(&mut self, _cx: &mut Cx) -> Option<&'static str> {
        if self.0 == 0 {
            Some("done")
        } else {
            self.0 -= 1;
            None
        }
    }
}
fn block_on<F: Step>(mut f: F) -> F::Output {
    let name = String::from("cx");
    let mut cx = Cx(&name);
    loop {
        if let Some(v) = budget(|| f.step(&mut cx)) {
            return v;
        }
    }
}
fn main() {
    println!("{}", block_on(Named(2)));
}
