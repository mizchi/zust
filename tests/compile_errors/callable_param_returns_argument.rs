struct Ctx(u8);
fn enter<F, R>(f: F) -> R where F: FnOnce(&Ctx) -> R {
    let c = Ctx(1);
    let r = &c;
    f(r)
}
fn main() {
    let v = enter(|c| c);
    println!("{}", v.0);
}
