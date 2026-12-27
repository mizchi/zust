fn get<F: Fn() -> u32>(f: &F) -> &dyn Fn() -> u32 {
    f as &_
}
fn slice(a: &mut [u32; 2]) -> &mut [u32] {
    a as &mut _
}
fn main() {
    let mut xs = [4, 5];
    slice(&mut xs)[0] = 7;
    let left = || xs[0];
    let right = &|| xs[1];
    let erased: &dyn Fn() -> u32 = right as &_;
    println!("{} {}", get(&left)(), erased());
}
