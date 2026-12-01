// A fn item cast to a fn pointer whose types are left to inference, `strip_pos as fn(_) -> _` (unicode-segmentation)
fn strip_pos((_, w): (usize, &str)) -> &str {
    w
}
fn twice(x: u32) -> u32 { x * 2 }
fn main() {
    let v: Vec<&str> = "a b".split(' ').enumerate().map(strip_pos as fn(_) -> _).collect();
    println!("{:?}", v);
    let f: fn(u32) -> u32 = twice as fn(_) -> _;
    let g: fn(u32) -> u32 = twice as fn(u32) -> _;
    println!("{} {}", f(3), g(4));
}
