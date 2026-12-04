// A boxed closure that gives a capture with a destructor away, called once through `F: FnOnce() -> R`
fn run<F: FnOnce() -> R, R>(f: F) -> R {
    f()
}
fn boxed<F: FnOnce() -> R, R>(f: F) -> R {
    run(Box::new(f))
}
struct Loud(&'static str);
impl Drop for Loud {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
fn main() {
    let s = String::from("moved");
    println!("{}", boxed(move || s + "!"));
    let l = Loud("captured");
    println!("{}", boxed(move || { let l = l; l.0.len() }));
    let k = Loud("kept");
    println!("{}", boxed(move || { let n = (&k).0.len(); n }));
    println!("end");
}
