fn run(x: Option<(&mut i32, &dyn Fn(usize) -> Option<(u32, u32)>)>) {
    let (a, f) = x.unwrap();
    println!("{} {:?}", a, f(1));
}
fn main() {
    let data = [(1u32, 2u32), (3, 4)];
    let mut x = Some(3);
    let loc = |at| data.get(at).copied();
    run(x.as_mut().map(|a| (a, &loc as &dyn Fn(usize) -> _)));
}
